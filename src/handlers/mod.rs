//! HTTP handlers, and the small helpers they share.
//!
//! Handlers are Laravel for Rust handlers in the `web` group: they take extractors (the app's
//! state through [`Intf`](crate::edge::Intf), the signed-in user, the session, route
//! parameters) and return `laravel::Result`s. Errors are Laravel errors, so a 403, 404 or 500
//! renders the error page ([`crate::pages::error_pages`]) and a field error ([`invalid`]) is a
//! `422` for JSON clients and a redirect back with `errors.<field>` for Inertia forms.

pub mod access_rules;
pub mod account;
pub mod accounts;
pub mod add_machine;
pub mod alerts;
pub mod api_tokens;
pub mod files;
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

use laravel::{
    auth::Auth,
    http::{Redirect, StatusCode},
};

use crate::{current_team::MaybeTeam, edge::Intf, error::AppError, guard::AuthUser};

/// What handlers return.
pub type Result<T, E = laravel::Error> = std::result::Result<T, E>;

/// `GET /`: signed out, the login page; without a team, the team picker; otherwise the
/// current team's first pool, or "create a pool" when it has none.
pub async fn home(Intf(cx): Intf, auth: Auth<AuthUser>, MaybeTeam(team): MaybeTeam) -> Result<Redirect> {
    use domain::store::PoolStore;
    if auth.user().await?.is_none() {
        return Ok(to("/login"));
    }
    let Some(team) = team else { return Ok(to(identity::teams::SELECT_PATH)) };
    let pools = cx.store.pools(domain::ids::TeamId(team.team.id)).await.map_err(server_error)?;
    Ok(match pools.first() {
        Some(p) => to(format!("/pools/{}", p.uuid)),
        None => to("/pools/create"),
    })
}

/// A `303 See Other` to `path`, as the toolkit's redirects were: browsers and Inertia follow it
/// with a `GET`.
pub(crate) fn to(path: impl Into<String>) -> Redirect {
    Redirect::to(path).status(StatusCode::SEE_OTHER)
}

/// A field error: `422 {"message", "errors": {field: [message]}}` for JSON clients, a
/// redirect back with `errors.<field>` for Inertia forms, as validation failures are.
pub(crate) fn invalid(field: &str, message: impl Into<String>) -> laravel::Error {
    laravel::validation::InvalidInput::new().with(field, message).into()
}

/// Log the error; the client gets a 500 (the error page).
pub(crate) fn server_error(e: impl std::fmt::Display) -> laravel::Error {
    tracing::error!(error = %e, "request failed");
    laravel::abort(500)
}

/// A 404 (the error page).
pub(crate) fn not_found() -> laravel::Error {
    laravel::abort(404)
}

/// A 403 (the error page).
pub(crate) fn forbidden() -> laravel::Error {
    laravel::abort(403)
}

/// A rate-limit refusal as a form error under `field`; anything else as itself.
pub(crate) fn limited(field: &str, e: AppError) -> laravel::Error {
    match e {
        AppError::TooManyRequests { retry_after } => {
            invalid(field, format!("Too many attempts. Try again in {} seconds.", retry_after.as_secs().max(1)))
        }
        other => other.into_laravel(),
    }
}
