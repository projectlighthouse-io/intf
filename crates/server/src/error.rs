//! The one app error. Library crates have their own `thiserror` types; everything ends
//! up here and becomes a response.

use route::{
    Body, IntoResponse,
    http::{Response, StatusCode},
};

/// Anything that can fail in a handler, command or at startup.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Bad or missing config. Startup only.
    #[error("config: {0}")]
    Config(String),
    /// Config files or env vars could not be loaded.
    #[error(transparent)]
    Load(#[from] configured::Error),
    /// A database call failed.
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    /// A migration failed or the migrations folder does not match the database.
    #[error("migrations: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// The route table is invalid. Startup only.
    #[error("routes: {0}")]
    Routes(#[from] route::BuildError),
}

impl IntoResponse for AppError {
    /// The details go to the log, never to the client.
    fn into_response(self) -> Response<Body> {
        tracing::error!(error = %self, "request failed");
        (StatusCode::INTERNAL_SERVER_ERROR, "server error").into_response()
    }
}
