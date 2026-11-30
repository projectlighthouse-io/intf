//! HTTP handlers.

use route::Cx;

use crate::{error::AppError, state::App};

/// `GET /up`: the process answers and the database responds. For load balancers and
/// uptime checks; says nothing else about the app.
pub async fn up(cx: Cx<App>) -> Result<&'static str, AppError> {
    sqlx::query("select 1").execute(cx.db.pool()).await?;
    Ok("ok")
}
