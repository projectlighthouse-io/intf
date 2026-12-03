use domain::{
    ids::{JoinAttemptId, JoinAttemptUuid, JoinTokenId, JoinTokenUuid, MachineId, MachineUuid, PoolId},
    join::{JoinAttempt, JoinError, JoinErrorKind, JoinToken, JoinTokenKind, NewJoinToken, StepState},
    store::{JoinAttemptStore, JoinTokenStore, StoreResult},
    time::{Stamp, Timestamp},
    types::{IpAddress, Label, MachineName, TokenHash},
};
use sqlx::types::Json;

use crate::{Pool, SqliteStore, db, one_row, unique};

/// Every column `JoinToken` reads.
const TOKEN: &str = "id, uuid, pool_id, name, prefix, token_hash, kind, max_uses, use_count, default_labels, \
                     expires_at, revoked_at, created_by, created_at";

/// Every column `JoinAttempt` reads.
const ATTEMPT: &str = "id, uuid, join_token_id, machine_id, source_ip, steps, last_error, created_at";

impl JoinTokenStore for SqliteStore {
    async fn create_join_token(&self, new: NewJoinToken, now: Timestamp) -> StoreResult<JoinToken> {
        run!(&self.pool, |p| {
            let max_uses = match new.kind {
                JoinTokenKind::SingleUse => 1,
                JoinTokenKind::Reusable => new.max_uses,
            };
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
            "INSERT INTO join_tokens (uuid, pool_id, name, prefix, token_hash, kind, max_uses, default_labels, expires_at, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             RETURNING {TOKEN}"
        )))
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
        .bind(Stamp(now))
        .fetch_one(p)
        .await
        .map_err(|e| unique(e, &[("join_tokens.token_hash", "token_hash"), ("join_tokens_token_hash_key", "token_hash")]))
        })
    }

    async fn find_join_token(&self, hash: &TokenHash) -> StoreResult<Option<JoinToken>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {TOKEN} \
             FROM join_tokens \
             WHERE token_hash = $1 AND pool_id IN (SELECT id FROM pools WHERE deleted_at IS NULL)"
            )))
            .bind(hash)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn join_token_uuid(&self, token: JoinTokenId) -> StoreResult<Option<JoinTokenUuid>> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT uuid FROM join_tokens WHERE id = $1")
                .bind(token)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }

    async fn find_join_token_by_uuid(&self, uuid: JoinTokenUuid) -> StoreResult<Option<JoinToken>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!("SELECT {TOKEN} FROM join_tokens WHERE uuid = $1")))
                .bind(uuid)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }

    async fn set_token_labels(&self, token: JoinTokenId, labels: &[Label]) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query("UPDATE join_tokens SET default_labels = $1 WHERE id = $2")
                .bind(Json(labels))
                .bind(token)
                .execute(p)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn join_tokens(&self, pool: PoolId) -> StoreResult<Vec<JoinToken>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {TOKEN} FROM join_tokens WHERE pool_id = $1 ORDER BY id DESC"
            )))
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn use_join_token(&self, hash: &TokenHash, now: Timestamp) -> StoreResult<Result<JoinToken, JoinErrorKind>> {
        run!(&self.pool, |p| {
            // One statement checks and spends, so two agents racing for the last use can't
            // both win. A deleted pool's tokens never work.
            let spent: Option<JoinToken> = sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "UPDATE join_tokens \
             SET use_count = use_count + 1 \
             WHERE token_hash = $1 \
               AND revoked_at IS NULL \
               AND expires_at > $2 \
               AND use_count < max_uses \
               AND pool_id IN (SELECT id FROM pools WHERE deleted_at IS NULL) \
             RETURNING {TOKEN}"
            )))
            .bind(hash)
            .bind(now)
            .fetch_optional(p)
            .await
            .map_err(db)?;
            if let Some(token) = spent {
                return Ok(Ok(token));
            }

            // Refused: find out why, for the join attempt's error.
            let token: Option<JoinToken> = sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {TOKEN} \
             FROM join_tokens \
             WHERE token_hash = $1 AND pool_id IN (SELECT id FROM pools WHERE deleted_at IS NULL)"
            )))
            .bind(hash)
            .fetch_optional(p)
            .await
            .map_err(db)?;
            Ok(Err(match token {
                None => JoinErrorKind::TokenInvalid,
                // Usable now but refused a moment ago: another agent took the last use.
                Some(t) => t.unusable(now).unwrap_or(JoinErrorKind::TokenUsedUp { max_uses: t.max_uses }),
            }))
        })
    }

    async fn token_machines(
        &self,
        pool: PoolId,
    ) -> StoreResult<Vec<(JoinTokenId, MachineUuid, MachineName, Timestamp)>> {
        let rows: Vec<(JoinTokenId, MachineUuid, MachineName, Stamp)> = run!(&self.pool, |p| {
            // The earliest attempt per token that got as far as a machine.
            sqlx::query_as(
                "SELECT a.join_token_id, m.uuid, m.name, MIN(a.created_at) \
             FROM join_attempts a \
             JOIN join_tokens t ON t.id = a.join_token_id \
             JOIN machines m ON m.id = a.machine_id \
             WHERE t.pool_id = $1 \
             GROUP BY a.join_token_id, m.uuid, m.name",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })?;
        Ok(rows.into_iter().map(|(token, uuid, name, at)| (token, uuid, name, at.0)).collect())
    }

    async fn revoke_join_token(&self, pool: PoolId, uuid: JoinTokenUuid, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE join_tokens SET revoked_at = COALESCE(revoked_at, $1) WHERE pool_id = $2 AND uuid = $3",
            )
            .bind(now)
            .bind(pool)
            .bind(uuid)
            .execute(p)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())
        })
    }
}

impl JoinAttemptStore for SqliteStore {
    async fn start_attempt(
        &self,
        token: JoinTokenId,
        source_ip: Option<IpAddress>,
        now: Timestamp,
    ) -> StoreResult<JoinAttempt> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO join_attempts (uuid, join_token_id, source_ip, steps, created_at) \
             VALUES ($1, $2, $3, $4, $5) \
             RETURNING {ATTEMPT}"
            )))
            .bind(JoinAttemptUuid::new())
            .bind(token)
            .bind(source_ip)
            .bind(Json(JoinAttempt::initial_steps()))
            .bind(Stamp(now))
            .fetch_one(p)
            .await
            .map_err(db)
        })
    }

    async fn token_attempt(&self, token: JoinTokenId) -> StoreResult<Option<JoinAttempt>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {ATTEMPT} FROM join_attempts WHERE join_token_id = $1 ORDER BY id DESC LIMIT 1"
            )))
            .bind(token)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn attempt(&self, uuid: JoinAttemptUuid) -> StoreResult<Option<JoinAttempt>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!("SELECT {ATTEMPT} FROM join_attempts WHERE uuid = $1")))
                .bind(uuid)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }

    async fn latest_attempt(&self, machine: MachineId) -> StoreResult<Option<JoinAttempt>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {ATTEMPT} FROM join_attempts WHERE machine_id = $1 ORDER BY id DESC LIMIT 1"
            )))
            .bind(machine)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn stalled_attempts(&self, cutoff: Timestamp) -> StoreResult<Vec<JoinAttempt>> {
        // The handshake is the last step; `running` there means the rest went fine.
        let last_status = match self.pool {
            Pool::Sqlite(_) => "JSON_EXTRACT(steps, '$[#-1].status')",
            Pool::Postgres(_) => "steps -> -1 ->> 'status'",
        };
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {ATTEMPT} \
                 FROM join_attempts \
                 WHERE last_error IS NULL AND created_at < $1 AND {last_status} = 'running'"
            )))
            .bind(Stamp(cutoff))
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn fail_attempt(&self, attempt: JoinAttemptId, steps: &[StepState], error: &JoinError) -> StoreResult<bool> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE join_attempts SET steps = $1, last_error = $2 WHERE id = $3 AND last_error IS NULL",
            )
            .bind(Json(steps))
            .bind(Json(error))
            .bind(attempt)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected() == 1)
        })
    }

    async fn update_attempt(
        &self,
        attempt: JoinAttemptId,
        machine: Option<MachineId>,
        steps: &[StepState],
        error: Option<&JoinError>,
    ) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
            "UPDATE join_attempts SET machine_id = COALESCE($1, machine_id), steps = $2, last_error = $3 WHERE id = $4",
        )
        .bind(machine)
        .bind(Json(steps))
        .bind(error.map(Json))
        .bind(attempt)
        .execute(p)
        .await
        .map_err(db)?;
            one_row(done.rows_affected())
        })
    }
}
