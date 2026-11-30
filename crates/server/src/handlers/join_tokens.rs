//! Join tokens: the secret an agent uses to join a pool. Shown once, stored hashed.

use std::time::Duration;

use domain::{
    activity::Activity,
    ids::{JoinTokenUuid, MachineUuid},
    join::{JoinToken, JoinTokenKind, NewJoinToken as NewJoinTokenRow},
    store::{JoinTokenStore, MachineStore, StoreError},
    time::{Rfc3339, Timestamp},
    types::{Label, Slug},
};
use route::{Body, Cx, IntoResponse, Json, Path, Redirect, http::Response, http::StatusCode};
use serde::{Deserialize, Serialize};
use session::Session;
use validate::Valid;

use super::{invalid, pools::PoolSummary, server_error};
use crate::{
    access::{ManagePool, PoolAccess},
    client_ip::ClientIp,
    requests::pools::NewJoinToken,
    secrets,
    state::App,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Flash key for the token just made: its secret is shown on the next page only.
const CREATED: &str = "join_token.created";

/// Most machines one reusable token may join.
const MAX_USES: i64 = 1000;

/// Where a token stands.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "tokens.ts")]
pub enum TokenState {
    /// Works.
    Active,
    /// Every use spent.
    Used,
    /// Past its expiry.
    Expired,
    /// Revoked.
    Revoked,
}

fn state(t: &JoinToken, now: Timestamp) -> TokenState {
    if t.revoked_at.is_some() {
        TokenState::Revoked
    } else if t.use_count >= t.max_uses {
        TokenState::Used
    } else if t.expires_at <= now {
        TokenState::Expired
    } else {
        TokenState::Active
    }
}

/// Which machine used a single-use token.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "tokens.ts", rename = "JoinTokenUse")]
pub struct UsedBy {
    uuid: MachineUuid,
    name: String,
    at: Rfc3339,
}

/// A token in the list. Never the secret or its hash.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "tokens.ts", rename = "JoinTokenRow")]
pub struct TokenRow {
    uuid: JoinTokenUuid,
    name: String,
    prefix: String,
    max_uses: i64,
    uses: i64,
    labels: Vec<Label>,
    state: TokenState,
    created_at: Rfc3339,
    expires_at: Rfc3339,
    used_by: Option<UsedBy>,
}

/// The secret of the token just made.
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "tokens.ts")]
pub struct CreatedToken {
    name: String,
    secret: String,
}

/// Props for `pools/tokens`.
#[derive(Serialize)]
pub struct TokensPage {
    pool: PoolSummary,
    tokens: Vec<TokenRow>,
    /// This page load only.
    created: Option<CreatedToken>,
}

/// `GET /pools/{pool}/settings/tokens`.
pub async fn index(cx: Cx<App>, access: PoolAccess, session: Session) -> Result<inertia::Page<TokensPage>> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let used = cx.store.token_machines(pool.id).await.map_err(server_error)?;
    let now = Timestamp::now();
    let tokens = cx
        .store
        .join_tokens(pool.id)
        .await
        .map_err(server_error)?
        .into_iter()
        .map(|t| {
            let used_by = (t.kind == JoinTokenKind::SingleUse)
                .then(|| used.iter().find(|(id, ..)| *id == t.id))
                .flatten()
                .map(|(_, uuid, name, at)| UsedBy { uuid: *uuid, name: name.to_string(), at: Rfc3339(*at) });
            TokenRow {
                uuid: t.uuid,
                state: state(&t, now),
                name: t.name,
                prefix: t.prefix.0,
                max_uses: t.max_uses,
                uses: t.use_count,
                labels: t.default_labels.0,
                created_at: Rfc3339(t.created_at),
                expires_at: Rfc3339(t.expires_at),
                used_by,
            }
        })
        .collect();
    let created = session.get(CREATED).ok().flatten();
    Ok(inertia::render("pools/tokens", TokensPage { pool: super::pools::summary(pool, &machines), tokens, created }))
}

/// `POST /pools/{pool}/tokens`. Owners and admins.
pub async fn store(
    cx: Cx<App>,
    ip: ClientIp,
    access: ManagePool,
    session: Session,
    input: Valid<Json<NewJoinToken>>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let max_uses: i64 = input
        .max_uses
        .trim()
        .parse()
        .ok()
        .filter(|n| (1..=MAX_USES).contains(n))
        .ok_or_else(|| invalid("max_uses", format!("Use 1 to {MAX_USES}.")))?;
    let labels = input
        .labels
        .iter()
        .map(|l| l.trim().parse::<Slug>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| invalid("labels", "Labels are lowercase letters, digits and '-'."))?;

    let secret = secrets::join_token().map_err(server_error)?;
    let now = Timestamp::now();
    let new = NewJoinTokenRow {
        pool_id: pool.id,
        name: input.name.trim().to_owned(),
        prefix: secret.prefix,
        token_hash: secret.hash,
        kind: if max_uses == 1 { JoinTokenKind::SingleUse } else { JoinTokenKind::Reusable },
        max_uses,
        default_labels: labels,
        expires_at: now.plus(Duration::from_secs(u64::from(input.expires_in_s))),
        created_by: domain::ids::UserId(access.user.id),
    };
    let token = cx.store.create_join_token(new, now).await.map_err(server_error)?;
    let created = CreatedToken { name: token.name.clone(), secret: secret.secret };
    if let Err(e) = session.flash(CREATED, &created) {
        tracing::error!(error = %e, "flashing the new join token");
    }
    crate::activity::pool(&cx, pool, access.user.id, Some(ip), Activity::JoinTokenCreated { token: token.uuid }).await;
    Ok(Redirect::to(format!("/pools/{}/settings/tokens", pool.uuid)))
}

/// `{token}` in the path.
#[derive(Deserialize)]
pub struct TokenPath {
    token: JoinTokenUuid,
}

/// `DELETE /pools/{pool}/tokens/{token}`. Owners and admins.
pub async fn destroy(
    cx: Cx<App>,
    ip: ClientIp,
    access: ManagePool,
    Path(TokenPath { token }): Path<TokenPath>,
) -> Result<Redirect> {
    let pool = &access.pool;
    match cx.store.revoke_join_token(pool.id, token, Timestamp::now()).await {
        Ok(()) => {}
        Err(StoreError::NotFound) => return Err(StatusCode::NOT_FOUND.into_response()),
        Err(e) => return Err(server_error(e)),
    }
    crate::activity::pool(&cx, pool, access.user.id, Some(ip), Activity::JoinTokenRevoked { token }).await;
    Ok(Redirect::to(format!("/pools/{}/settings/tokens", pool.uuid)))
}
