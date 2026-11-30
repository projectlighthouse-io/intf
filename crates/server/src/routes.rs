//! The route table and the layers around it.

use std::convert::Infallible;

use route::{
    BuildError, IntoResponse, Router, Routes,
    http::{Request, StatusCode},
};
use tower::{
    ServiceBuilder,
    util::{MapRequestLayer, MapResponseLayer},
};

use crate::{
    client_ip, handlers,
    middleware::{self, TraceLayer},
    state::App,
};

/// Every route in one place.
pub fn register(r: &mut Router<App>) {
    r.get("/up", handlers::up).name("up");
}

/// Build the routes with the request id, tracing and security-header layers. Unmatched
/// paths get a 404 that goes through the same layers.
pub fn build(app: App) -> Result<Routes, BuildError> {
    let hsts = app.cfg.server.hsts;
    let headers = MapResponseLayer::new(move |res| middleware::security_headers(res, hsts));

    let trusted: std::sync::Arc<[ipnet::IpNet]> = app.cfg.server.trusted_proxies.clone().into();
    let client_ip = MapRequestLayer::new(move |req| client_ip::tag(req, &trusted));

    let mut r = Router::new();
    // First layer added is the outermost: the client IP is known before the span opens,
    // and the span covers the header layer.
    r.layer(client_ip.clone()).layer(TraceLayer).layer(headers.clone());
    register(&mut r);
    // Router layers don't wrap the fallback, so it gets its own copy.
    r.fallback(
        ServiceBuilder::new()
            .layer(TraceLayer)
            .layer(headers)
            .service_fn(not_found),
    );
    r.build(app)
}

async fn not_found(_: Request<route::Body>) -> Result<route::http::Response<route::Body>, Infallible> {
    Ok((StatusCode::NOT_FOUND, "not found").into_response())
}
