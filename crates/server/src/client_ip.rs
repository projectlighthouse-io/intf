//! The client's real IP, through trusted reverse proxies.

use std::net::IpAddr;

use ipnet::IpNet;
use route::{
    Body, ClientAddr, FromRequestParts, IntoResponse,
    http::{HeaderMap, Request, Response, StatusCode, request::Parts},
};

/// The client IP for this request, in request extensions. Missing only when the
/// request did not come through `route::serve` (some tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

/// As a handler input. Missing only if the client-IP layer didn't run, a wiring bug.
impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    async fn from_request_parts(parts: &mut Parts, _: &std::sync::Arc<S>) -> Result<Self, Response<Body>> {
        parts.extensions.get::<Self>().copied().ok_or_else(|| {
            tracing::error!("no client IP on the request; is the client-IP layer installed?");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        })
    }
}

/// The same, in a Laravel handler: `client_ip::tag` ran as the route group's layer.
impl laravel::axum::extract::FromRequestParts<()> for ClientIp {
    type Rejection = laravel::axum::response::Response;

    async fn from_request_parts(parts: &mut Parts, (): &()) -> Result<Self, Self::Rejection> {
        <Self as FromRequestParts<()>>::from_request_parts(parts, &std::sync::Arc::new(()))
            .await
            .map_err(crate::edge::axum_response)
    }
}

/// Who is asking: the client IP and the `User-Agent`. The user agent is for telling one
/// browser from another, never for trusting anything.
pub struct Visitor {
    /// See [`ClientIp`].
    pub ip: ClientIp,
    /// The raw header, cut to 512 characters.
    pub user_agent: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for Visitor {
    async fn from_request_parts(parts: &mut Parts, app: &std::sync::Arc<S>) -> Result<Self, Response<Body>> {
        let ip = ClientIp::from_request_parts(parts, app).await?;
        let ua = parts.headers.get(route::http::header::USER_AGENT).and_then(|v| v.to_str().ok());
        Ok(Self { ip, user_agent: ua.map(|s| s.chars().take(512).collect()) })
    }
}

/// Resolve the client IP and store it as [`ClientIp`]. For `tower::util::MapRequestLayer`.
///
/// `ClientAddr` is rewritten to the client's address too: toolkit layers (login
/// throttling, the session's device list) read it, and behind a proxy it would
/// otherwise be the proxy for everyone.
pub fn tag<B>(mut req: Request<B>, trusted: &[IpNet]) -> Request<B> {
    if let Some(&ClientAddr(peer)) = req.extensions().get::<ClientAddr>() {
        let ip = resolve(peer.ip(), req.headers(), trusted);
        req.extensions_mut().insert(ClientIp(ip));
        req.extensions_mut().insert(ClientAddr(std::net::SocketAddr::new(ip, peer.port())));
    }
    req
}

/// The client IP for a connection from `peer`.
///
/// `X-Forwarded-For` is only believed when `peer` is a trusted proxy; anyone else could
/// write any address into it. Proxies append, so the header is walked right to left,
/// skipping trusted proxies; the first address that is not one is the client. An entry
/// that does not parse stops the walk: the hop before it is the last one we can trust.
pub fn resolve(peer: IpAddr, headers: &HeaderMap, trusted: &[IpNet]) -> IpAddr {
    let is_trusted = |ip: &IpAddr| trusted.iter().any(|net| net.contains(ip));
    let mut client = peer.to_canonical();
    if !is_trusted(&client) {
        return client;
    }
    // Several headers count as one comma-separated list, in order.
    let hops: Vec<&str> =
        headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).collect();
    for hop in hops.iter().rev() {
        let Ok(ip) = hop.trim().parse::<IpAddr>().map(|ip| ip.to_canonical()) else {
            break;
        };
        client = ip;
        if !is_trusted(&ip) {
            break;
        }
    }
    client
}

#[cfg(test)]
mod tests {
    use route::http::HeaderValue;

    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("ip")
    }

    fn xff(values: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in values {
            h.append("x-forwarded-for", HeaderValue::from_str(v).expect("header"));
        }
        h
    }

    fn proxies() -> Vec<IpNet> {
        vec!["10.0.0.0/8".parse().expect("net"), "127.0.0.1/32".parse().expect("net")]
    }

    #[test]
    fn tag_rewrites_client_addr_for_toolkit_layers() {
        let mut req = Request::new(());
        req.headers_mut().append("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
        req.extensions_mut().insert(ClientAddr("127.0.0.1:5000".parse().expect("addr")));
        let req = tag(req, &proxies());
        assert_eq!(req.extensions().get::<ClientIp>(), Some(&ClientIp(ip("1.2.3.4"))));
        assert_eq!(req.extensions().get::<ClientAddr>().map(|a| a.0.ip()), Some(ip("1.2.3.4")));
    }

    #[test]
    fn untrusted_peer_header_is_ignored() {
        assert_eq!(resolve(ip("203.0.113.7"), &xff(&["1.2.3.4"]), &proxies()), ip("203.0.113.7"));
    }

    #[test]
    fn no_trusted_proxies_means_peer() {
        assert_eq!(resolve(ip("127.0.0.1"), &xff(&["1.2.3.4"]), &[]), ip("127.0.0.1"));
    }

    #[test]
    fn walks_right_to_left_past_trusted_hops() {
        // Client spoofed 6.6.6.6; the real client is 1.2.3.4, then two of our proxies.
        let h = xff(&["6.6.6.6, 1.2.3.4", "10.0.0.5"]);
        assert_eq!(resolve(ip("127.0.0.1"), &h, &proxies()), ip("1.2.3.4"));
    }

    #[test]
    fn trusted_peer_without_header_is_the_client() {
        assert_eq!(resolve(ip("10.0.0.1"), &HeaderMap::new(), &proxies()), ip("10.0.0.1"));
    }

    #[test]
    fn garbage_stops_at_last_good_hop() {
        assert_eq!(resolve(ip("127.0.0.1"), &xff(&["1.2.3.4, nonsense, 10.0.0.9"]), &proxies()), ip("10.0.0.9"));
    }

    #[test]
    fn ipv4_mapped_peer_is_matched_as_ipv4() {
        assert_eq!(resolve(ip("::ffff:127.0.0.1"), &xff(&["1.2.3.4"]), &proxies()), ip("1.2.3.4"));
    }
}
