//! Layers wrapped around every request: request id and tracing span, security headers.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};

use route::{
    Body,
    http::{HeaderMap, HeaderName, HeaderValue, Request, Response, header},
};
use tower::{Layer, Service};
use tracing::Instrument;

use crate::client_ip::ClientIp;

/// Header carrying the request id in and out.
pub const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// The id of the current request, in request extensions for handlers that need it.
#[derive(Debug, Clone)]
pub struct RequestId(pub HeaderValue);

/// Give each request an id, run it inside a `request` span and log one line when it
/// finishes. A well-formed incoming `x-request-id` (from a proxy) is kept so logs join
/// up; anything else is replaced. Only the path is logged: query strings can hold tokens.
#[derive(Debug, Clone, Copy, Default)]
pub struct TraceLayer;

impl<S> Layer<S> for TraceLayer {
    type Service = Trace<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Trace { inner }
    }
}

/// Service made by [`TraceLayer`].
#[derive(Debug, Clone)]
pub struct Trace<S> {
    inner: S,
}

// Generic over the request body (like `throttle::layer`): naming `route::Body` here
// trips a higher-ranked `Send` error on its boxed error type.
impl<S, B> Service<Request<B>> for Trace<S>
where
    S: Service<Request<B>, Response = Response<Body>, Error = Infallible> + Send,
    S::Future: Send + 'static,
{
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<B>) -> Self::Future {
        let id = req.headers().get(&REQUEST_ID).filter(|v| is_valid_id(v)).cloned().unwrap_or_else(new_id);
        req.headers_mut().insert(REQUEST_ID, id.clone());
        req.extensions_mut().insert(RequestId(id.clone()));

        let client_ip = req.extensions().get::<ClientIp>().map(|c| c.0);
        // Partial reloads are mostly polls; logged at debug so they don't drown the log.
        let partial = req.headers().contains_key("x-inertia-partial-data");
        let span = tracing::info_span!(
            "request",
            method = %req.method(),
            path = %req.uri().path(),
            request_id = id.to_str().unwrap_or_default(),
            client_ip = client_ip.map(tracing::field::display),
        );
        let start = Instant::now();
        let fut = span.in_scope(|| self.inner.call(req));

        Box::pin(
            async move {
                let Ok(mut res) = fut.await;
                let status = res.status().as_u16();
                let latency_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                if partial && status < 400 {
                    tracing::debug!(status, latency_ms, "response");
                } else {
                    tracing::info!(status, latency_ms, "response");
                }
                res.headers_mut().insert(REQUEST_ID, id);
                Ok(res)
            }
            .instrument(span),
        )
    }
}

/// 1 to 64 of `[A-Za-z0-9._-]`: safe to echo and to log.
fn is_valid_id(v: &HeaderValue) -> bool {
    let b = v.as_bytes();
    (1..=64).contains(&b.len()) && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
}

fn new_id() -> HeaderValue {
    let id = uuid::Uuid::now_v7().simple().to_string();
    HeaderValue::from_str(&id).unwrap_or_else(|_| HeaderValue::from_static("invalid"))
}

/// The Content-Security-Policy. Scripts only from the panel (and the Vite dev server when
/// one is set); styles also inline, because Vue transitions and xterm set them; sockets to
/// the panel's own origin (the terminal).
pub fn csp(app_url: &str, dev_origin: Option<&str>) -> String {
    let ws = app_url.trim_end_matches('/').replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    let (dev, dev_ws) = match dev_origin {
        Some(o) => (format!(" {o}"), format!(" {}", o.replacen("http://", "ws://", 1))),
        None => (String::new(), String::new()),
    };
    format!(
        // ponytail: 'unsafe-inline' styles because Inertia's progress bar injects a <style>
        // tag; scripts stay strict. Drop it if that bar goes or takes a nonce.
        "default-src 'self'; script-src 'self'{dev}; style-src 'self' 'unsafe-inline'{dev}; img-src 'self' data:; \
         font-src 'self'{dev}; connect-src 'self' {ws}{dev}{dev_ws}; object-src 'none'; base-uri 'self'; \
         form-action 'self'; frame-ancestors 'none'"
    )
}

/// One year, subdomains included.
const HSTS: &str = "max-age=31536000; includeSubDomains";

/// Add the security headers to a response, keeping any a handler set itself.
/// `hsts` only when served over HTTPS (see `server.hsts`).
pub fn security_headers(mut res: Response<Body>, csp: &HeaderValue, hsts: bool) -> Response<Body> {
    set_security_headers(res.headers_mut(), csp, hsts);
    res
}

/// [`security_headers`] on a header map: for Laravel routes too. Headers already set win.
pub fn set_security_headers(h: &mut HeaderMap, csp: &HeaderValue, hsts: bool) {
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert_with(|| csp.clone());
    let mut set = |name: HeaderName, value: &'static str| {
        h.entry(name).or_insert(HeaderValue::from_static(value));
    };
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::X_FRAME_OPTIONS, "DENY");
    set(header::REFERRER_POLICY, "strict-origin-when-cross-origin");
    set(HeaderName::from_static("cross-origin-opener-policy"), "same-origin");
    set(HeaderName::from_static("permissions-policy"), "camera=(), microphone=(), geolocation=(), payment=()");
    if hsts {
        set(header::STRICT_TRANSPORT_SECURITY, HSTS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csp_follows_the_panel_and_dev_server() {
        let prod = csp("https://panel.sam.dev", None);
        assert!(
            prod.contains("script-src 'self';") && prod.contains("connect-src 'self' wss://panel.sam.dev;"),
            "{prod}"
        );
        let dev = csp("http://localhost:3000", Some("http://localhost:5173"));
        assert!(dev.contains("script-src 'self' http://localhost:5173;"), "{dev}");
        assert!(dev.contains("ws://localhost:3000 http://localhost:5173 ws://localhost:5173"), "{dev}");
    }

    #[test]
    fn request_ids_from_outside_are_checked() {
        assert!(is_valid_id(&HeaderValue::from_static("abc-123_x.y")));
        assert!(!is_valid_id(&HeaderValue::from_static("")));
        assert!(!is_valid_id(&HeaderValue::from_static("has space")));
        assert!(!is_valid_id(&HeaderValue::from_str(&"a".repeat(65)).expect("ascii")));
        assert!(is_valid_id(&new_id()));
    }
}
