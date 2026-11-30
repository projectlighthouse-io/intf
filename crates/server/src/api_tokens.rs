//! API tokens: made on the account page, shown once, stored as a SHA-256 hash. Using one
//! (Bearer auth, the `api` rate limit) arrives with the API routes.

use std::time::Duration;

use db::Uuid;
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
    pub uuid: Uuid<ApiToken>,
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
    ) -> Result<String, auth::Error> {
        store::run!(&self.pool, |p| {
            let secret = format!("intf_{}", auth::issue_token(self, user, name, ttl).await?);
            // `issue_token` stored the hash of its token; ours carries a prefix, so store the
            // hash of what the person will actually send, and the scopes.
            let issued = secret.trim_start_matches("intf_");
            sqlx::query("UPDATE api_tokens SET token_hash = $1, scopes = $2 WHERE token_hash = $3")
                .bind(auth::hash_token(&secret))
                .bind(Json(scopes))
                .bind(auth::hash_token(issued))
                .execute(p)
                .await?;
            Ok(secret)
        })
    }

    /// Revoke one of the user's tokens. `false` if it isn't theirs.
    pub async fn revoke_api_token(&self, user: i64, token: Uuid<ApiToken>) -> Result<bool, sqlx::Error> {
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

/// What `auth` needs to issue tokens (and, once the API exists, to check them).
impl auth::Tokens for UserStore {
    async fn by_token_hash(&self, hash: &str) -> Result<Option<auth::TokenOwner<User>>, auth::Error> {
        store::run!(&self.pool, |p| {
            let row: Option<(i64, Option<i64>)> =
                sqlx::query_as("SELECT user_id, expires_at FROM api_tokens WHERE token_hash = $1")
                    .bind(hash)
                    .fetch_optional(p)
                    .await?;
            let Some((id, expires_at)) = row else { return Ok(None) };
            Ok(auth::Provider::find(self, id).await?.map(|user| (user, expires_at)))
        })
    }

    async fn store_token(&self, id: i64, token: auth::NewToken) -> Result<(), auth::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query(
                "INSERT INTO api_tokens (uuid, user_id, name, token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(Uuid::<ApiToken>::new())
            .bind(id)
            .bind(token.name)
            .bind(token.hash)
            .bind(token.expires_at)
            .execute(p)
            .await?;
            Ok(())
        })
    }

    async fn delete_token(&self, hash: &str) -> Result<(), auth::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query("DELETE FROM api_tokens WHERE token_hash = $1").bind(hash).execute(p).await?;
            Ok(())
        })
    }
}
