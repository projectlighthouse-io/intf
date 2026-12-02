//! What no route matched: a file the binary carries (`/build/…`, `/agent/…`; see `build.rs`),
//! else a file under `public/` on disk (a dev checkout), else the error page as a 404.

use laravel::{
    axum::{
        body::Body,
        http::{Method, header},
    },
    http::{IntoResponse, Request, Response},
};
use tower::ServiceExt;

/// The router's fallback, in the `web` group (so a missing page renders `errors/show`).
pub async fn serve(request: Request) -> super::Result<Response> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(super::not_found());
    }
    if let Some(response) = embedded(request.path()) {
        return Ok(response);
    }
    let app = crate::framework::state().await.ok_or_else(|| laravel::abort(503))?;
    let public = app.cfg.server.root.join("public");
    let response = tower_http::services::ServeDir::new(public)
        .oneshot(request.into_http())
        .await
        .map_err(super::server_error)?;
    if !response.status().is_success() && !response.status().is_redirection() {
        return Err(super::not_found());
    }
    Ok(response.map(Body::new).into_response())
}

/// A file the binary carries, for `/build/…` or `/agent/…`.
fn embedded(path: &str) -> Option<Response> {
    let path = path.trim_start_matches('/');
    let bytes = crate::embedded::file(path)?;
    // Hashed build assets never change; agents and the manifest do.
    let cache = if path.starts_with("build/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    Some(
        (
            [(header::CONTENT_TYPE, crate::embedded::content_type(path)), (header::CACHE_CONTROL, cache)],
            Body::from(bytes),
        )
            .into_response(),
    )
}
