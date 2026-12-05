//! Routes without a middleware group (no session, no CSRF): health checks, the installer, and
//! the agent sockets. Our security headers ([`crate::edge::Headers`]) go on each.

use std::sync::Arc;

use laravel::{
    axum::http::HeaderValue,
    http::middleware::{LimitBody, LimitUploads, Timeout},
    routing::Router,
};

/// Register them. `csp` and `hsts` are our security headers; `trusted` the proxies whose
/// forwarded client IP counts.
pub fn register(route: &mut Router, csp: &HeaderValue, hsts: bool, trusted: &Arc<[ipnet::IpNet]>) {
    // No session: health checks and the installer, with our security headers.
    route.middleware(crate::edge::Headers { csp: csp.clone(), hsts }).group(|route| {
        route.get("/up", crate::edge::up);
        route.get("/health/live", crate::edge::live);
        route.get("/health/ready", crate::edge::ready);
        route.get("/install.sh", crate::edge::install_script);
    });
    // Agents: WebSockets, authenticated by their own credential. The client IP
    // (through trusted proxies) is the join limit's key and goes on record.
    let trusted = trusted.clone();
    let tag = tower::util::MapRequestLayer::new(move |req| crate::client_ip::tag(req, &trusted));
    route
        .middleware((laravel::http::layer(tag), crate::edge::Headers { csp: csp.clone(), hsts }))
        .middleware(LimitBody::none())
        .middleware(LimitUploads::none())
        .middleware(Timeout::none())
        .group(|route| {
            route.get(proto::JOIN_PATH, crate::agents::join::join);
            route.get(proto::CONNECT_PATH, crate::agents::connect::connect);
        });
}
