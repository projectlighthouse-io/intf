use domain::{
    ids::{JoinAttemptId, JoinAttemptUuid, JoinTokenId, JoinTokenUuid, MachineId, MachineUuid, PoolId},
    join::{JoinAttempt, JoinError, JoinErrorKind, JoinToken, JoinTokenKind, NewJoinToken, StepState},
    store::{JoinAttemptStore, JoinTokenStore, StoreResult},
    time::Timestamp,
    types::{IpAddress, Label, MachineName, TokenHash},
};
use sqlx::types::Json;

use crate::{SqliteStore, db, one_row, unique};

/// Every column `JoinToken` reads.
const TOKEN: &str = "id, uuid, pool_id, name, prefix, token_hash, kind, max_uses, use_count, default_labels, \
                     expires_at, revoked_at, created_by, created_at";

/// Every column `JoinAttempt` reads.
const ATTEMPT: &str = "id, uuid, join_token_id, machine_id, source_ip, steps, last_error, created_at";

impl JoinTokenStore for SqliteStore {
    async fn create_join_token(&self, new: NewJoinToken, now: Timestamp) -> StoreResult<JoinToken> {
        let max_uses = match new.kind {
            JoinTokenKind::SingleUse => 1,
            JoinTokenKind::Reusable => new.max_uses,
        };
        sqlx::query_as(&format!(
            "insert into join_tokens \
                (uuid, pool_id, name, prefix, token_hash, kind, max_uses, default_labels, expires_at, created_by, created_at) \
             values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) returning {TOKEN}"
        ))
        .bind(JoinTokenUuid::new())
        .bind(new.pool_id)
        .bind(new.name)
        .bind(new.prefix)
        .bind(new.token_hash)
        .bind(new.kind)
        .bind(max_uses)
        .bind(Json(new.default_labels))
        .bind(new.expires_at)
        .bind(new.created_by)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| unique(e, &[("join_tokens.token_hash", "token_hash")]))
    }

    async fn find_join_token(&self, hash: &TokenHash) -> StoreResult<Option<JoinToken>> {
        sqlx::query_as(&format!(
            "select {TOKEN} from join_tokens \
             where token_hash = ? and pool_id in (select id from pools where deleted_at is null)"
        ))
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)
    }

    async fn find_join_token_by_uuid(&self, uuid: JoinTokenUuid) -> StoreResult<Option<JoinToken>> {
        sqlx::query_as(&format!("select {TOKEN} from join_tokens where uuid = ?"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn set_token_labels(&self, token: JoinTokenId, labels: &[Label]) -> StoreResult<()> {
        let done = sqlx::query("update join_tokens set default_labels = ? where id = ?")
            .bind(Json(labels))
            .bind(token)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        one_row(done.rows_affected())
    }

    async fn join_tokens(&self, pool: PoolId) -> StoreResult<Vec<JoinToken>> {
        sqlx::query_as(&format!("select {TOKEN} from join_tokens where pool_id = ? order by id desc"))
            .bind(pool)
            .fetch_all(&self.pool)
            .await
            .map_err(db)
    }

    async fn use_join_token(&self, hash: &TokenHash, now: Timestamp) -> StoreResult<Result<JoinToken, JoinErrorKind>> {
        // One statement checks and spends, so two agents racing for the last use can't
        // both win. A deleted pool's tokens never work.
        let spent: Option<JoinToken> = sqlx::query_as(&format!(
            "update join_tokens set use_count = use_count + 1 \
             where token_hash = ? and revoked_at is null and expires_at > ? and use_count < max_uses \
               and pool_id in (select id from pools where deleted_at is null) \
             returning {TOKEN}"
        ))
        .bind(hash)
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)?;
        if let Some(token) = spent {
            return Ok(Ok(token));
        }

        // Refused: find out why, for the join attempt's error.
        let token: Option<JoinToken> = sqlx::query_as(&format!(
            "select {TOKEN} from join_tokens \
             where token_hash = ? and pool_id in (select id from pools where deleted_at is null)"
        ))
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)?;
        Ok(Err(match token {
            None => JoinErrorKind::TokenInvalid,
            // Usable now but refused a moment ago: another agent took the last use.
            Some(t) => t.unusable(now).unwrap_or(JoinErrorKind::TokenUsedUp { max_uses: t.max_uses }),
        }))
    }

    async fn token_machines(
        &self,
        pool: PoolId,
    ) -> StoreResult<Vec<(JoinTokenId, MachineUuid, MachineName, Timestamp)>> {
        // The earliest attempt per token that got as far as a machine.
        sqlx::query_as(
            "select a.join_token_id, m.uuid, m.name, min(a.created_at) \
             from join_attempts a \
             join join_tokens t on t.id = a.join_token_id \
             join machines m on m.id = a.machine_id \
             where t.pool_id = ? \
             group by a.join_token_id",
        )
        .bind(pool)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn revoke_join_token(&self, pool: PoolId, uuid: JoinTokenUuid, now: Timestamp) -> StoreResult<()> {
        let done =
            sqlx::query("update join_tokens set revoked_at = coalesce(revoked_at, ?) where pool_id = ? and uuid = ?")
                .bind(now)
                .bind(pool)
                .bind(uuid)
                .execute(&self.pool)
                .await
                .map_err(db)?;
        one_row(done.rows_affected())
    }
}

impl JoinAttemptStore for SqliteStore {
    async fn start_attempt(
        &self,
        token: JoinTokenId,
        source_ip: Option<IpAddress>,
        now: Timestamp,
    ) -> StoreResult<JoinAttempt> {
        sqlx::query_as(&format!(
            "insert into join_attempts (uuid, join_token_id, source_ip, steps, created_at) \
             values (?, ?, ?, ?, ?) returning {ATTEMPT}"
        ))
        .bind(JoinAttemptUuid::new())
        .bind(token)
        .bind(source_ip)
        .bind(Json(JoinAttempt::initial_steps()))
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db)
    }

    async fn token_attempt(&self, token: JoinTokenId) -> StoreResult<Option<JoinAttempt>> {
        sqlx::query_as(&format!("select {ATTEMPT} from join_attempts where join_token_id = ? order by id desc limit 1"))
            .bind(token)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn attempt(&self, uuid: JoinAttemptUuid) -> StoreResult<Option<JoinAttempt>> {
        sqlx::query_as(&format!("select {ATTEMPT} from join_attempts where uuid = ?"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn latest_attempt(&self, machine: MachineId) -> StoreResult<Option<JoinAttempt>> {
        sqlx::query_as(&format!("select {ATTEMPT} from join_attempts where machine_id = ? order by id desc limit 1"))
            .bind(machine)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn stalled_attempts(&self, cutoff: Timestamp) -> StoreResult<Vec<JoinAttempt>> {
        // The handshake is the last step; `running` there means the rest went fine.
        sqlx::query_as(&format!(
            "select {ATTEMPT} from join_attempts \
             where last_error is null and created_at < ? \
               and json_extract(steps, '$[#-1].status') = 'running'"
        ))
        .bind(cutoff)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn update_attempt(
        &self,
        attempt: JoinAttemptId,
        machine: Option<MachineId>,
        steps: &[StepState],
        error: Option<&JoinError>,
    ) -> StoreResult<()> {
        let done = sqlx::query(
            "update join_attempts set machine_id = coalesce(?, machine_id), steps = ?, last_error = ? where id = ?",
        )
        .bind(machine)
        .bind(Json(steps))
        .bind(error.map(Json))
        .bind(attempt)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        one_row(done.rows_affected())
    }
}
