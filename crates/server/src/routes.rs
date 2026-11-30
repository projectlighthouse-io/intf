//! The route table and the layers around it.

use std::convert::Infallible;

use route::{
    IntoResponse, Router, Routes,
    http::{Request, StatusCode},
};
use tower::{
    ServiceBuilder,
    util::{MapRequestLayer, MapResponseLayer},
};

use crate::{
    client_ip,
    error::AppError,
    handlers,
    middleware::{self, TraceLayer},
    state::App,
};

/// Every route in one place.
pub fn register(r: &mut Router<App>) {
    r.get("/up", handlers::up).name("up");
}

/// Build the routes with every layer: client IP, request id and tracing, security
/// headers, session, CSRF and Inertia. Unmatched paths get a 404 through the first three.
pub fn build(app: App) -> Result<Routes, AppError> {
    let hsts = app.cfg.server.hsts;
    let headers = MapResponseLayer::new(move |res| middleware::security_headers(res, hsts));

    let trusted: std::sync::Arc<[ipnet::IpNet]> = app.cfg.server.trusted_proxies.clone().into();
    let client_ip = MapRequestLayer::new(move |req| client_ip::tag(req, &trusted));

    let mut r = Router::new();
    // First layer added is the outermost: the client IP is known before the span opens,
    // and the span covers the header layer.
    r.layer(client_ip.clone()).layer(TraceLayer).layer(headers.clone());

    let secure = app.cfg.server.secure_cookies;
    let sessions = session::layer(
        session::SqliteStore::new(app.db.pool().clone()),
        app.cfg.cookie_codec()?,
    )
    .config(session::Config {
        secure,
        ..app.cfg.session.clone()
    })
    .map_err(|e| AppError::Config(format!("session: {e}")))?;
    r.layer(sessions);
    // Every POST/PUT/PATCH/DELETE needs the token Inertia sends from the XSRF-TOKEN cookie.
    r.layer(csrf::layer::<session::Session>().secure(secure));
    // ponytail: no root template or Vite assets until the frontend lands (floor 6); Inertia
    // visits (JSON) work, a plain browser visit gets the toolkit's bare page.
    r.layer(inertia::layer());

    register(&mut r);
    // Router layers don't wrap the fallback, so it gets its own copy.
    r.fallback(
        ServiceBuilder::new()
            .layer(TraceLayer)
            .layer(headers)
            .service_fn(not_found),
    );
    Ok(r.build(app)?)
}

async fn not_found(_: Request<route::Body>) -> Result<route::http::Response<route::Body>, Infallible> {
    Ok((StatusCode::NOT_FOUND, "not found").into_response())
}
