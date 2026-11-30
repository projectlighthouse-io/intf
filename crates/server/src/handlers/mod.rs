//! HTTP handlers.

use route::Cx;

use crate::{error::AppError, state::App};

/// Liveness: the process answers and the database responds.
pub async fn health(cx: Cx<App>) -> Result<&'static str, AppError> {
    sqlx::query("select 1").execute(cx.db.pool()).await?;
    Ok("ok")
}
