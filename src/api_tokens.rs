//! API tokens: made on the account page, shown once, stored as a SHA-256 hash. Using one
//! (Bearer auth, the `api` rate limit) arrives with the API routes.

use std::time::Duration;

use domain::ids::StoredUuid;
use laravel::{db::Json, model::create};
use serde::{Deserialize, Serialize};

use crate::{
    models::ApiTokenRow,
    users::{User, UserStore},
};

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
#[derive(Debug)]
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
    ///
    /// # Errors
    /// The database.
    pub async fn api_tokens(&self, user: i64) -> laravel::Result<Vec<ApiToken>> {
        let rows =
            ApiTokenRow::query().filter(ApiTokenRow::user_id.eq(user)).order_by(ApiTokenRow::id.desc()).get().await?;
        Ok(rows.into_iter().map(ApiToken::from).collect())
    }

    /// Make a token; returns the secret, the only time it exists outside the database's hash.
    ///
    /// # Errors
    /// The database.
    pub async fn create_api_token(
        &self,
        user: &User,
        name: &str,
        scopes: &[Scope],
        ttl: Option<Duration>,
    ) -> laravel::Result<String> {
        let secret = format!("intf_{}", crate::users::random_token());
        let expires_at = ttl.map(|ttl| {
            domain::time::Timestamp::now().secs().saturating_add(i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX))
        });
        create!(ApiTokenRow {
            uuid: StoredUuid::new(),
            user_id: user.id,
            name,
            token_hash: crate::users::hash_token(&secret),
            scopes: Json(scopes.to_vec()),
            expires_at,
        })
        .await?;
        Ok(secret)
    }

    /// Revoke one of the user's tokens. `false` if it isn't theirs.
    ///
    /// # Errors
    /// The database.
    pub async fn revoke_api_token(&self, user: i64, token: StoredUuid) -> laravel::Result<bool> {
        let deleted =
            ApiTokenRow::query().filter(ApiTokenRow::user_id.eq(user) & ApiTokenRow::uuid.eq(token)).delete().await?;
        Ok(deleted > 0)
    }
}
