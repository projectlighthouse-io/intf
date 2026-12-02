//! The props of the UI's error page (`errors/show`), which [`crate::pages::error_pages`]
//! renders for a 403, 404 or 500.

use domain::time::{Rfc3339, Timestamp};
use laravel::axum::http::StatusCode;
use serde::Serialize;

/// Where "back" goes.
#[derive(Serialize)]
struct Back {
    label: &'static str,
    href: &'static str,
}

/// Props for `errors/show`.
#[derive(Serialize)]
struct ErrorPage {
    status: u16,
    request: String,
    back: Option<Back>,
    /// For server errors: what to quote to whoever runs the panel.
    request_id: Option<String>,
    version: &'static str,
    at: Rfc3339,
}

/// The `errors/show` props for `status` on `request` (`"GET /path"`), with the request id a
/// server error shows.
pub fn props(status: StatusCode, request: String, id: Option<String>) -> serde_json::Value {
    let page = ErrorPage {
        status: status.as_u16(),
        request,
        back: (status != StatusCode::INTERNAL_SERVER_ERROR).then_some(Back { label: "Back to your pools", href: "/" }),
        request_id: (status == StatusCode::INTERNAL_SERVER_ERROR).then_some(id).flatten(),
        version: env!("CARGO_PKG_VERSION"),
        at: Rfc3339(Timestamp::now()),
    };
    serde_json::to_value(page).unwrap_or_else(|_| serde_json::json!({ "status": status.as_u16() }))
}
