//! `api_tokens`: a user's API tokens, stored as SHA-256 hashes.

use domain::ids::StoredUuid;
use laravel::{db, model::model, time::Timestamp};

use crate::api_tokens::{ApiToken, Scope};

/// One API token.
#[model(table = "api_tokens")]
pub(crate) struct ApiTokenRow {
    pub id: i64,
    /// Public id.
    pub uuid: StoredUuid,
    pub user_id: i64,
    pub name: String,
    /// SHA-256 of the secret, lowercase hex.
    pub token_hash: String,
    pub scopes: db::Json<Vec<Scope>>,
    /// Unix seconds.
    pub last_used_at: Option<i64>,
    /// Unix seconds; `None` never expires.
    pub expires_at: Option<i64>,
    pub created_at: Timestamp,
}

impl From<ApiTokenRow> for ApiToken {
    fn from(row: ApiTokenRow) -> Self {
        Self {
            uuid: row.uuid,
            name: row.name,
            scopes: row.scopes,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
        }
    }
}
