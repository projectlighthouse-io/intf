//! HTTP handlers, and the small helpers they share.

// Handlers return a ready response as their error (a 422 with field errors, a 404).
// It is large, and that is fine: it is built once, on the way out.
#![allow(clippy::result_large_err)]

pub mod access_rules;
pub mod account;
pub mod accounts;
pub mod add_machine;
pub mod alerts;
pub mod api_tokens;
pub mod fleet;
pub mod join_tokens;
pub mod logs;
pub mod machines;
pub mod notifications;
pub mod passkeys;
pub mod pool_pages;
pub mod pools;
pub mod social;
pub mod teams;
pub mod terminals;
pub mod two_factor;
pub mod updates;

use auth::Auth;
use route::{
    Body, Cx, IntoResponse, Redirect,
    http::{Response, StatusCode},
};
use validate::Errors;

use crate::{error::AppError, state::App, users::User};

/// `GET /health/live`: the process answers. Never touches the database, so a slow
/// database doesn't get the process restarted.
pub async fn live(_: Cx<App>) -> Result<&'static str, AppError> {
    Ok("ok")
}

/// `GET /health/ready`: send traffic here. 503 while draining (SIGTERM) or when the
/// database doesn't answer.
pub async fn ready(cx: Cx<App>) -> Result<Response<Body>, AppError> {
    if cx.is_draining() {
        return Ok((StatusCode::SERVICE_UNAVAILABLE, "draining").into_response());
    }
    domain::store::TeamStore::ping(&cx.store).await?;
    Ok("ok".into_response())
}

/// `GET /up`: the process answers and the database responds. For load balancers and
/// uptime checks; says nothing else about the app.
pub async fn up(cx: Cx<App>) -> Result<&'static str, AppError> {
    domain::store::TeamStore::ping(&cx.store).await?;
    Ok("ok")
}

/// `GET /`: signed out, the login page; without a team, the team picker; otherwise the
/// current team's first pool, or "create a pool" when it has none.
pub async fn home(
    cx: Cx<App>,
    auth: Auth<User>,
    current: ::teams::CurrentTeam<crate::access::TeamRole>,
) -> Result<Redirect, Response<Body>> {
    use domain::store::PoolStore;
    let (Some(_), Some(team)) = (auth.user(), current.as_ref()) else {
        return Ok(if auth.user().is_none() {
            Redirect::to_route("login")
        } else {
            Redirect::to_route("teams.select")
        });
    };
    let pools = cx.store.pools(domain::ids::TeamId(team.team.id)).await.map_err(server_error)?;
    Ok(match pools.first() {
        Some(p) => Redirect::to(format!("/pools/{}", p.uuid)),
        None => Redirect::to_route("pools.create"),
    })
}

/// A 422 with one message under `field`, the shape validation failures have, so
/// forms show it next to the field.
pub(crate) fn invalid(field: &'static str, message: impl Into<String>) -> Response<Body> {
    let mut errors = Errors::new();
    errors.add(field, message.into());
    errors.into_response()
}

/// Log the error; the client gets a bare 500.
pub(crate) fn server_error(e: impl std::fmt::Display) -> Response<Body> {
    tracing::error!(error = %e, "request failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// A rate-limit refusal as a form error under `field`; anything else as itself.
pub(crate) fn limited(field: &'static str, e: AppError) -> Response<Body> {
    match e {
        AppError::TooManyRequests { retry_after } => {
            invalid(field, format!("Too many attempts. Try again in {} seconds.", retry_after.as_secs().max(1)))
        }
        other => other.into_response(),
    }
}
