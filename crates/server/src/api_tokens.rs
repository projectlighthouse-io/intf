//! API tokens: made on the account page, shown once, stored as a SHA-256 hash. Using one
//! (Bearer auth, the `api` rate limit) arrives with the API routes.

use std::time::Duration;

use domain::ids::StoredUuid;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use crate::users::{User, UserStore};

/// What a token may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Scope {
    /// List and read pools.
    #[serde(rename = "pools:read")]
    PoolsRead,
    /// Create, change and delete pools.
    #[serde(rename = "pools:write")]
    PoolsWrite,
    /// List and read machines.
    #[serde(rename = "machines:read")]
    MachinesRead,
    /// Add, change and remove machines.
    #[serde(rename = "machines:write")]
    MachinesWrite,
    /// Open terminals.
    #[serde(rename = "terminal")]
    Terminal,
}

impl Scope {
    /// Every scope, for the create page.
    pub const ALL: [Self; 5] =
        [Self::PoolsRead, Self::PoolsWrite, Self::MachinesRead, Self::MachinesWrite, Self::Terminal];
}

/// A token as its owner sees it: never the secret or the hash.
#[derive(Debug, sqlx::FromRow)]
pub struct ApiToken {
    /// Public id.
    pub uuid: StoredUuid,
    /// e.g. "cli-macbook".
    pub name: String,
    /// What it may do.
    pub scopes: Json<Vec<Scope>>,
    /// Unix seconds.
    pub last_used_at: Option<i64>,
    /// Unix seconds; `None` never expires.
    pub expires_at: Option<i64>,
}

impl UserStore {
    /// The user's tokens, newest first.
    pub async fn api_tokens(&self, user: i64) -> Result<Vec<ApiToken>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_as(
            "SELECT uuid, name, scopes, last_used_at, expires_at FROM api_tokens WHERE user_id = $1 ORDER BY id DESC",
        )
        .bind(user)
        .fetch_all(p)
        .await
        })
    }

    /// Make a token; returns the secret, the only time it exists outside the database's hash.
    pub async fn create_api_token(
        &self,
        user: &User,
        name: &str,
        scopes: &[Scope],
        ttl: Option<Duration>,
    ) -> Result<String, sqlx::Error> {
        let secret = format!("intf_{}", crate::users::random_token());
        let expires_at = ttl.map(|ttl| {
            domain::time::Timestamp::now().secs().saturating_add(i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX))
        });
        store::run!(&self.pool, |p| {
            sqlx::query(
                "INSERT INTO api_tokens (uuid, user_id, name, token_hash, scopes, expires_at) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(StoredUuid::new())
            .bind(user.id)
            .bind(name)
            .bind(crate::users::hash_token(&secret))
            .bind(Json(scopes))
            .bind(expires_at)
            .execute(p)
            .await
            .map(drop)
        })?;
        Ok(secret)
    }

    /// Revoke one of the user's tokens. `false` if it isn't theirs.
    pub async fn revoke_api_token(&self, user: i64, token: StoredUuid) -> Result<bool, sqlx::Error> {
        store::run!(&self.pool, |p| {
            let done = sqlx::query("DELETE FROM api_tokens WHERE user_id = $1 AND uuid = $2")
                .bind(user)
                .bind(token)
                .execute(p)
                .await?;
            Ok(done.rows_affected() > 0)
        })
    }
}
