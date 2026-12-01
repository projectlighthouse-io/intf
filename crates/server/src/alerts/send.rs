//! Sending one message to one channel. HTTP channels go only to public addresses (unless
//! `[alerts] allow_private_targets`): the address is checked after DNS and the connection
//! is pinned to it, so a channel can't be pointed at the panel's own network, and DNS
//! can't change its answer between the check and the request.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use hmac::{Hmac, Mac};
use reqwest::Url;
use sha2::Sha256;

use super::channels::ChannelConfig;
use crate::state::App;

/// One message.
#[derive(Debug, Clone)]
pub struct Message<'a> {
    /// One line.
    pub title: &'a str,
    /// Details.
    pub body: &'a str,
    /// Full URL of the page to look at.
    pub link: Option<&'a str>,
    /// `opened`, `closed` or `test`.
    pub event: &'a str,
    /// The delivery's public id: receivers can drop duplicates by it.
    pub id: &'a str,
}

/// Whether `ip` is on the public internet: not loopback, private, link-local, shared
/// (CGNAT), documentation, benchmarking, multicast or unspecified.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(v6),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 198 && (18..20).contains(&b))
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || first == 0x2001 && ip.segments()[1] == 0x0db8)
}

/// Resolve `url`'s host and check where it points. Returns the host and the address to
/// connect to.
async fn target(url: &Url, allow_private: bool) -> Result<(String, SocketAddr), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs".into());
    }
    let host = url.host_str().ok_or("the URL has no host")?.to_owned();
    let port = url.port_or_known_default().ok_or("the URL has no port")?;
    let lookup = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<SocketAddr> =
        tokio::net::lookup_host((lookup, port)).await.map_err(|e| format!("can't resolve {host}: {e}"))?.collect();
    let first = *addrs.first().ok_or_else(|| format!("{host} has no address"))?;
    if !allow_private && addrs.iter().any(|a| !is_public(a.ip())) {
        return Err(format!("{host} points at a private address; channels may only reach the internet"));
    }
    Ok((host, first))
}

/// POST `body` to `url`, pinned to the checked address, no redirects, 10 s at most.
async fn post(app: &App, url: &str, body: Vec<u8>, headers: &[(&str, String)]) -> Result<(), String> {
    let url = Url::parse(url).map_err(|e| e.to_string())?;
    let (host, addr) = target(&url, app.cfg.alerts.allow_private_targets).await?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .resolve(&host, addr)
        .user_agent(concat!("intf/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.post(url).body(body);
    for (name, value) in headers {
        req = req.header(*name, value);
    }
    let res = req.send().await.map_err(|e| format!("request failed: {}", without_url(&e)))?;
    let status = res.status();
    if status.is_success() {
        return Ok(());
    }
    let text: String = res.text().await.unwrap_or_default().chars().take(200).collect();
    Err(format!("HTTP {status}{}", if text.is_empty() { String::new() } else { format!(": {text}") }))
}

/// reqwest errors print the URL, which for a webhook is a secret.
fn without_url(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "couldn't connect".into()
    } else {
        e.to_string().split(" for url").next().unwrap_or_default().to_owned()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `sha256=<hex>` of `"{timestamp}.{body}"` keyed with the channel's secret.
pub fn signature(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("sha256={}", hex(&mac.finalize().into_bytes()))
}

fn text(m: &Message<'_>, bold: &str) -> String {
    let mut s = format!("{bold}{}{bold}", m.title);
    if !m.body.is_empty() {
        s.push('\n');
        s.push_str(m.body);
    }
    if let Some(link) = m.link {
        s.push('\n');
        s.push_str(link);
    }
    s
}

/// Send `m` through `config`. The error says why, for the channel's "last failed".
pub async fn send(app: &App, config: &ChannelConfig, m: &Message<'_>) -> Result<(), String> {
    let json = |v: serde_json::Value| serde_json::to_vec(&v).unwrap_or_default();
    let ct = ("content-type", "application/json".to_owned());
    match config {
        ChannelConfig::Email { to } => {
            let template = include_str!("../../../../resources/mail/alert.md");
            let link = m.link.unwrap_or(&app.cfg.app.url);
            let message = mail::Template::parse(template)
                .and_then(|t| t.message(to, &[("title", m.title), ("body", m.body), ("link", link)]))
                .map_err(|e| e.to_string())?;
            app.mailer.send(message).await.map_err(|e| e.to_string())
        }
        ChannelConfig::Discord { url } => {
            post(
                app,
                url,
                json(serde_json::json!({ "content": text(m, "**"), "allowed_mentions": { "parse": [] } })),
                &[ct],
            )
            .await
        }
        ChannelConfig::Slack { url } => post(app, url, json(serde_json::json!({ "text": text(m, "*") })), &[ct]).await,
        ChannelConfig::Ntfy { url, token } => {
            let mut headers = vec![("title", m.title.to_owned())];
            if let Some(link) = m.link {
                headers.push(("click", link.to_owned()));
            }
            if let Some(t) = token {
                headers.push(("authorization", format!("Bearer {t}")));
            }
            post(app, url, m.body.as_bytes().to_vec(), &headers).await
        }
        ChannelConfig::Webhook { url, secret } => {
            let now = domain::time::Timestamp::now().secs();
            let body = json(serde_json::json!({
                "id": m.id, "event": m.event, "title": m.title, "body": m.body, "link": m.link, "sent_at": now,
            }));
            let headers =
                [ct, ("x-intf-timestamp", now.to_string()), ("x-intf-signature", signature(secret, now, &body))];
            post(app, url, body, &headers).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_public() {
        for ip in [
            "10.80.1.2",
            "192.168.1.1",
            "172.16.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "224.0.0.1",
        ] {
            assert!(!is_public(ip.parse().expect("ip")), "{ip}");
        }
        for ip in ["1.1.1.1", "203.0.114.1", "2606:4700::1111"] {
            assert!(is_public(ip.parse().expect("ip")), "{ip}");
        }
    }

    #[tokio::test]
    async fn private_targets_are_refused_unless_allowed() {
        let url = Url::parse("http://127.0.0.1:9/hook").expect("url");
        assert!(target(&url, false).await.expect_err("refused").contains("private"));
        assert_eq!(target(&url, true).await.expect("allowed").1, "127.0.0.1:9".parse().expect("addr"));
    }

    #[test]
    fn signature_is_hmac_sha256_of_timestamp_and_body() {
        // RFC 4231-style check against an independent computation.
        let sig = signature("key", 1, b"{}");
        let mut mac = Hmac::<Sha256>::new_from_slice(b"key").expect("mac");
        mac.update(b"1.{}");
        assert_eq!(sig, format!("sha256={}", hex(&mac.finalize().into_bytes())));
        assert_ne!(signature("key", 2, b"{}"), sig, "the timestamp is signed");
    }
}
