//! Security headers every response carries (see [`crate::edge::Headers`]). Request ids and
//! request logging are Laravel's.

use laravel::axum::http::{HeaderMap, HeaderName, HeaderValue, header};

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

/// Add the security headers, keeping any a handler set itself. `hsts` only when served over
/// HTTPS (see `server.hsts`).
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
}
