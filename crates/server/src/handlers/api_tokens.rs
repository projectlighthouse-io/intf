//! Making and revoking API tokens on the account page.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use std::time::Duration;

use db::Uuid;
use domain::activity::Activity;
use serde::{Deserialize, Serialize};

use super::server_error;
use crate::{
    api_tokens::{ApiToken, Scope},
    client_ip::ClientIp,
    requests::api_tokens::NewApiToken,
    state::App,
    users::{User, UserStore},
};

/// Flash key for the secret of the token just made: shown once.
pub(crate) const CREATED: &str = "api_token_created";

/// The token just made, for the next page only.
#[derive(Serialize, Deserialize)]
pub struct CreatedToken {
    /// What it's called.
    pub name: String,
    /// The secret. Never shown again.
    pub secret: String,
}

/// Props for `account/tokens-create` (page built in floor 6).
#[derive(Serialize)]
pub struct CreatePage {
    scopes: [Scope; 5],
}

/// `GET /account/tokens/create`.
pub async fn create_page(_: Authenticated<crate::guard::AuthUser>) -> inertia::Page {
    inertia::render("account/tokens-create", CreatePage { scopes: Scope::ALL })
}

/// `POST /account/tokens`. Sudo mode: a token is a lasting way in.
pub async fn store(
    cx: crate::edge::Intf,
    ip: ClientIp,
    user: crate::sudo::RecentlyConfirmed,
    session: Session,
    input: Valid<NewApiToken>,
) -> super::Result<Redirect> {
    let ttl = input.expires_in_days.map(|d| Duration::from_secs(u64::from(d) * 86_400));
    // Not a scope at all: the body doesn't parse, as before (400).
    let mut scopes = input
        .scopes
        .iter()
        .map(|s| serde_json::from_value::<Scope>(serde_json::Value::String(s.clone())))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| laravel::abort(400))?;
    if scopes.is_empty() {
        return Err(super::invalid("scopes", "This field is required."));
    }
    scopes.sort();
    scopes.dedup();
    let users = UserStore { pool: cx.pool.clone() };
    let secret = users.create_api_token(&user, input.name.trim(), &scopes, ttl).await.map_err(server_error)?;
    let name = input.name.trim().to_owned();
    crate::activity::account(&cx, user.id, Some(ip), Activity::ApiTokenCreated { name }).await;
    session.flash(CREATED, &CreatedToken { name: input.name.trim().to_owned(), secret });
    Ok(super::to("/account"))
}

/// `DELETE /account/tokens/{token}`.
pub async fn destroy(
    cx: crate::edge::Intf,
    ip: ClientIp,
    user: Authenticated<crate::guard::AuthUser>,
    Params(token): Params<String>,
) -> super::Result<Redirect> {
    let token: Uuid<ApiToken> = token.parse().map_err(|_| super::not_found())?;
    let users = UserStore { pool: cx.pool.clone() };
    match users.revoke_api_token(user.id, token).await.map_err(server_error)? {
        true => {
            crate::activity::account(&cx, user.id, Some(ip), Activity::ApiTokenRevoked).await;
            Ok(super::to("/account"))
        }
        false => Err(super::not_found()),
    }
}
