//! The one app error. Library crates have their own `thiserror` types; everything ends
//! up here and becomes a response.

use std::time::Duration;

use laravel::{
    axum::http::{HeaderValue, StatusCode, header},
    http::{IntoResponse, Response},
};

/// Anything that can fail in a handler, command or at startup.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Bad or missing config. Startup only.
    #[error("config: {0}")]
    Config(String),
    /// Config files or env vars could not be loaded.
    #[error(transparent)]
    Load(#[from] crate::config::LoadError),
    /// A database call failed.
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    /// A store call failed.
    #[error("store: {0}")]
    Store(#[from] domain::store::StoreError),
    /// A migration failed or the migrations folder does not match the database.
    #[error("migrations: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// A rate limit could not be checked: a store failure or a request missing a key part.
    #[error("rate limit: {0}")]
    RateLimit(String),
    /// Over a rate limit. Answers `429` with `Retry-After`.
    #[error("too many requests")]
    TooManyRequests {
        /// When the client may try again.
        retry_after: Duration,
    },
}

impl IntoResponse for AppError {
    /// The details go to the log, never to the client.
    fn into_response(self) -> Response {
        if let Self::TooManyRequests { retry_after } = self {
            let mut res = (StatusCode::TOO_MANY_REQUESTS, "too many requests").into_response();
            res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(retry_after_secs(retry_after)));
            return res;
        }
        tracing::error!(error = %self, "request failed");
        (StatusCode::INTERNAL_SERVER_ERROR, "server error").into_response()
    }
}

/// Whole seconds, rounded up: rounding down would invite a retry that is still too early.
fn retry_after_secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

impl AppError {
    /// As a Laravel error, for handlers: `429` with `Retry-After` for a rate limit, else a
    /// logged `500` (the error page).
    pub fn into_laravel(self) -> laravel::Error {
        if let Self::TooManyRequests { retry_after } = self {
            return laravel::abort(429).with_header(header::RETRY_AFTER, retry_after_secs(retry_after).to_string());
        }
        tracing::error!(error = %self, "request failed");
        laravel::abort(500)
    }
}
