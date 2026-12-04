//! `join_tokens` and `join_attempts`: how machines join a pool, and how each try went.

use domain::{
    ids::{JoinAttemptId, JoinAttemptUuid, JoinTokenId, JoinTokenUuid, MachineId, PoolId, UserId},
    join::{JoinAttempt, JoinError, JoinToken, JoinTokenKind, StepState},
    store::StoreError,
    time::Timestamp,
    types::{Label, TokenHash, TokenPrefix},
};
use laravel::{db::Json, model::model};

use super::corrupt;

/// One row of `join_tokens`. A deleted pool's tokens are never found: filter by
/// `pool_id` in live pools.
#[model(table = "join_tokens", route_key = "uuid")]
pub(crate) struct JoinTokenRow {
    #[key]
    pub id: i64,
    pub uuid: JoinTokenUuid,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub name: String,
    pub prefix: String,
    /// SHA-256 of the token; never serialized.
    #[serde(skip)]
    pub token_hash: Vec<u8>,
    pub kind: JoinTokenKind,
    pub max_uses: i64,
    #[default]
    pub use_count: i64,
    pub default_labels: Json<Vec<Label>>,
    pub expires_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
    #[serde(skip)]
    pub created_by: UserId,
    pub created_at: laravel::time::Timestamp,
}

impl From<JoinTokenRow> for JoinToken {
    fn from(row: JoinTokenRow) -> Self {
        Self {
            id: JoinTokenId(row.id),
            uuid: row.uuid,
            pool_id: row.pool_id,
            name: row.name,
            prefix: TokenPrefix(row.prefix),
            token_hash: TokenHash(row.token_hash),
            kind: row.kind,
            max_uses: row.max_uses,
            use_count: row.use_count,
            default_labels: row.default_labels,
            expires_at: row.expires_at,
            revoked_at: row.revoked_at,
            created_by: row.created_by,
            created_at: row.created_at.into(),
        }
    }
}

/// One row of `join_attempts`. Its `steps` change as the join goes.
#[model(table = "join_attempts", route_key = "uuid")]
pub(crate) struct JoinAttemptRow {
    #[key]
    pub id: i64,
    pub uuid: JoinAttemptUuid,
    #[serde(skip)]
    pub join_token_id: JoinTokenId,
    #[serde(skip)]
    pub machine_id: Option<MachineId>,
    pub source_ip: Option<String>,
    pub steps: Json<Vec<StepState>>,
    pub last_error: Option<JoinError>,
    pub created_at: laravel::time::Timestamp,
}

impl TryFrom<JoinAttemptRow> for JoinAttempt {
    type Error = StoreError;

    fn try_from(row: JoinAttemptRow) -> Result<Self, StoreError> {
        Ok(Self {
            id: JoinAttemptId(row.id),
            uuid: row.uuid,
            join_token_id: row.join_token_id,
            machine_id: row.machine_id,
            source_ip: row.source_ip.map(|ip| ip.parse()).transpose().map_err(corrupt("join_attempts.source_ip"))?,
            steps: row.steps,
            last_error: row.last_error.map(Json),
            created_at: row.created_at.into(),
        })
    }
}
