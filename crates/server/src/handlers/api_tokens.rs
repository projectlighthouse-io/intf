//! Making and revoking API tokens on the account page.

use std::time::Duration;

use auth::{Authed, RecentlyConfirmed};
use db::Uuid;
use domain::activity::Activity;
use route::{Body, Cx, IntoResponse, Json, Path, Redirect, http::Response, http::StatusCode};
use serde::{Deserialize, Serialize};
use session::Session;
use validate::Valid;

use super::server_error;
use crate::{
    api_tokens::{ApiToken, Scope},
    client_ip::ClientIp,
    requests::api_tokens::NewApiToken,
    state::App,
    users::{User, UserStore},
};

/// Flash key for the secret of the token just made: shown once.
pub(crate) const CREATED: &str = "api_token.created";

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
pub async fn create_page(_: Authed<User>) -> inertia::Page<CreatePage> {
    inertia::render("account/tokens-create", CreatePage { scopes: Scope::ALL })
}

/// `POST /account/tokens`. Sudo mode: a token is a lasting way in.
pub async fn store(
    cx: Cx<App>,
    ip: ClientIp,
    user: RecentlyConfirmed<User>,
    session: Session,
    input: Valid<Json<NewApiToken>>,
) -> Result<Redirect, Response<Body>> {
    let ttl = input.expires_in_days.map(|d| Duration::from_secs(u64::from(d) * 86_400));
    let mut scopes = input.scopes.clone();
    scopes.sort();
    scopes.dedup();
    let users = UserStore { pool: cx.pool.clone() };
    let secret = users.create_api_token(&user, input.name.trim(), &scopes, ttl).await.map_err(server_error)?;
    let name = input.name.trim().to_owned();
    crate::activity::account(&cx, user.id, Some(ip), Activity::ApiTokenCreated { name }).await;
    if let Err(e) = session.flash(CREATED, &CreatedToken { name: input.name.trim().to_owned(), secret }) {
        tracing::error!(error = %e, "flashing the new token");
    }
    Ok(Redirect::to_route("account"))
}

/// `DELETE /account/tokens/{token}`.
pub async fn destroy(
    cx: Cx<App>,
    ip: ClientIp,
    user: Authed<User>,
    Path(token): Path<Uuid<ApiToken>>,
) -> Result<Redirect, Response<Body>> {
    let users = UserStore { pool: cx.pool.clone() };
    match users.revoke_api_token(user.id, token).await.map_err(server_error)? {
        true => {
            crate::activity::account(&cx, user.id, Some(ip), Activity::ApiTokenRevoked).await;
            Ok(Redirect::to_route("account"))
        }
        false => Err(StatusCode::NOT_FOUND.into_response()),
    }
}
