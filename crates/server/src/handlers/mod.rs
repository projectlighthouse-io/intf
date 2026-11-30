//! HTTP handlers, and the small helpers they share.

// Handlers return a ready response as their error (a 422 with field errors, a 404).
// It is large, and that is fine: it is built once, on the way out.
#![allow(clippy::result_large_err)]

pub mod account;
pub mod accounts;
pub mod api_tokens;
pub mod passkeys;
pub mod social;
pub mod teams;
pub mod two_factor;

use auth::Auth;
use route::{
    Body, Cx, IntoResponse, Redirect,
    http::{Response, StatusCode},
};
use validate::Errors;

use crate::{error::AppError, state::App, users::User};

/// `GET /up`: the process answers and the database responds. For load balancers and
/// uptime checks; says nothing else about the app.
pub async fn up(cx: Cx<App>) -> Result<&'static str, AppError> {
    sqlx::query("select 1").execute(cx.db.pool()).await?;
    Ok("ok")
}

/// `GET /`: signed out, the login page; without a team, the team picker; otherwise the
/// account page for now (the current team's first pool once pools exist, floor 3).
pub async fn home(auth: Auth<User>, current: ::teams::CurrentTeam<crate::access::TeamRole>) -> Redirect {
    match (auth.user(), current.as_ref()) {
        (None, _) => Redirect::to_route("login"),
        (Some(_), None) => Redirect::to_route("teams.select"),
        (Some(_), Some(_)) => Redirect::to_route("account"),
    }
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
