use domain::{
    ids::{JoinAttemptId, JoinAttemptUuid, JoinTokenId, JoinTokenUuid, MachineId, MachineUuid, PoolId},
    join::{JoinAttempt, JoinError, JoinErrorKind, JoinToken, JoinTokenKind, NewJoinToken, StepState},
    store::{JoinAttemptStore, JoinTokenStore, StoreResult},
    time::Timestamp,
    types::{IpAddress, Label, MachineName, TokenHash},
};
use laravel::db::{self, Json, col};

use crate::{
    Pool, SqliteStore,
    models::{self, JoinAttemptRow, JoinTokenRow, PoolRow, alive, corrupt},
    one_row,
};

/// Tokens of live pools: a deleted pool's tokens are never found and never work.
fn live_tokens() -> db::Builder<JoinTokenRow> {
    JoinTokenRow::query().filter(JoinTokenRow::pool_id.is_in(PoolRow::query().scope(alive).select_column(PoolRow::id)))
}

impl JoinTokenStore for SqliteStore {
    async fn create_join_token(&self, new: NewJoinToken, now: Timestamp) -> StoreResult<JoinToken> {
        let max_uses = match new.kind {
            JoinTokenKind::SingleUse => 1,
            JoinTokenKind::Reusable => new.max_uses,
        };
        let row = JoinTokenRow::create()
            .uuid(JoinTokenUuid::new())
            .pool_id(new.pool_id)
            .name(new.name)
            .prefix(new.prefix.0)
            .token_hash(new.token_hash.0)
            .kind(new.kind)
            .max_uses(max_uses)
            .default_labels(Json(new.default_labels))
            .expires_at(new.expires_at)
            .created_by(new.created_by)
            .created_at(now.to_laravel())
            .await
            .map_err(|e| {
                models::unique(
                    e,
                    &[("join_tokens.token_hash", "token_hash"), ("join_tokens_token_hash_unique", "token_hash")],
                )
            })?;
        Ok(row.into())
    }

    async fn find_join_token(&self, hash: &TokenHash) -> StoreResult<Option<JoinToken>> {
        let row =
            live_tokens().filter(JoinTokenRow::token_hash.eq(hash.0.clone())).first().await.map_err(models::db)?;
        Ok(row.map(Into::into))
    }

    async fn join_token_uuid(&self, token: JoinTokenId) -> StoreResult<Option<JoinTokenUuid>> {
        JoinTokenRow::query().filter(JoinTokenRow::id.eq(token.0)).value(JoinTokenRow::uuid).await.map_err(models::db)
    }

    async fn find_join_token_by_uuid(&self, uuid: JoinTokenUuid) -> StoreResult<Option<JoinToken>> {
        let row = JoinTokenRow::query().filter(JoinTokenRow::uuid.eq(uuid)).first().await.map_err(models::db)?;
        Ok(row.map(Into::into))
    }

    async fn set_token_labels(&self, token: JoinTokenId, labels: &[Label]) -> StoreResult<()> {
        let done = JoinTokenRow::query()
            .filter(JoinTokenRow::id.eq(token.0))
            .update()
            .default_labels(Json(labels.to_vec()))
            .await
            .map_err(models::db)?;
        one_row(done)
    }

    async fn join_tokens(&self, pool: PoolId) -> StoreResult<Vec<JoinToken>> {
        let rows = JoinTokenRow::query()
            .filter(JoinTokenRow::pool_id.eq(pool))
            .order_by(JoinTokenRow::id.desc())
            .get()
            .await
            .map_err(models::db)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn use_join_token(&self, hash: &TokenHash, now: Timestamp) -> StoreResult<Result<JoinToken, JoinErrorKind>> {
        // One statement checks and spends, so two agents racing for the last use can't both
        // win. A deleted pool's tokens never work. The model's update can't return the row,
        // so this one is written out.
        let token_hash = hash.0.clone();
        let spent: Option<JoinTokenRow> = db::query!(
            "UPDATE join_tokens \
             SET use_count = use_count + 1 \
             WHERE token_hash = {token_hash} \
               AND revoked_at IS NULL \
               AND expires_at > {now} \
               AND use_count < max_uses \
               AND pool_id IN (SELECT id FROM pools WHERE deleted_at IS NULL) \
             RETURNING *"
        )
        .update_returning_as()
        .await
        .map_err(models::db)?;
        if let Some(token) = spent {
            return Ok(Ok(token.into()));
        }

        // Refused: find out why, for the join attempt's error.
        let token: Option<JoinToken> = self.find_join_token(hash).await?;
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
        let rows: Vec<(JoinTokenId, MachineUuid, String, laravel::time::Timestamp)> = JoinAttemptRow::query()
            .join("join_tokens", col("join_tokens.id").eq(col("join_attempts.join_token_id")))
            .join("machines", col("machines.id").eq(col("join_attempts.machine_id")))
            .filter(col("join_tokens.pool_id").eq(pool))
            .select_column(col("join_attempts.join_token_id"))
            .add_select([
                col("machines.uuid").into(),
                col("machines.name").into(),
                col("join_attempts.created_at").min().alias("created_at"),
            ])
            .group_by(["join_attempts.join_token_id", "machines.uuid", "machines.name"])
            .get()
            .await
            .map_err(models::db)?;
        rows.into_iter()
            .map(|(token, uuid, name, at)| {
                Ok((token, uuid, name.try_into().map_err(corrupt("machines.name"))?, at.into()))
            })
            .collect()
    }

    async fn revoke_join_token(&self, pool: PoolId, uuid: JoinTokenUuid, now: Timestamp) -> StoreResult<()> {
        // Revoking twice keeps the first time.
        let done = JoinTokenRow::query()
            .filter(JoinTokenRow::pool_id.eq(pool))
            .filter(JoinTokenRow::uuid.eq(uuid))
            .update_values(db::values! { revoked_at: db::raw!("COALESCE(revoked_at, {now})") })
            .await
            .map_err(models::db)?;
        one_row(done)
    }
}

impl JoinAttemptStore for SqliteStore {
    async fn start_attempt(
        &self,
        token: JoinTokenId,
        source_ip: Option<IpAddress>,
        now: Timestamp,
    ) -> StoreResult<JoinAttempt> {
        JoinAttemptRow::create()
            .uuid(JoinAttemptUuid::new())
            .join_token_id(token)
            .source_ip(source_ip.map(|ip| ip.to_string()))
            .steps(Json(JoinAttempt::initial_steps()))
            .created_at(now.to_laravel())
            .await
            .map_err(models::db)?
            .try_into()
    }

    async fn token_attempt(&self, token: JoinTokenId) -> StoreResult<Option<JoinAttempt>> {
        let row = JoinAttemptRow::query()
            .filter(JoinAttemptRow::join_token_id.eq(token))
            .order_by(JoinAttemptRow::id.desc())
            .first()
            .await
            .map_err(models::db)?;
        row.map(JoinAttempt::try_from).transpose()
    }

    async fn attempt(&self, uuid: JoinAttemptUuid) -> StoreResult<Option<JoinAttempt>> {
        let row = JoinAttemptRow::query().filter(JoinAttemptRow::uuid.eq(uuid)).first().await.map_err(models::db)?;
        row.map(JoinAttempt::try_from).transpose()
    }

    async fn latest_attempt(&self, machine: MachineId) -> StoreResult<Option<JoinAttempt>> {
        let row = JoinAttemptRow::query()
            .filter(JoinAttemptRow::machine_id.eq(machine))
            .order_by(JoinAttemptRow::id.desc())
            .first()
            .await
            .map_err(models::db)?;
        row.map(JoinAttempt::try_from).transpose()
    }

    async fn stalled_attempts(&self, cutoff: Timestamp) -> StoreResult<Vec<JoinAttempt>> {
        // The handshake is the last step; `running` there means the rest went fine.
        let last_running = match self.pool {
            Pool::Sqlite(_) => db::raw!("JSON_EXTRACT(steps, '$[#-1].status') = 'running'"),
            Pool::Postgres(_) => db::raw!("steps -> -1 ->> 'status' = 'running'"),
        };
        let rows = JoinAttemptRow::query()
            .filter(JoinAttemptRow::last_error.is_null())
            .filter(JoinAttemptRow::created_at.lt(cutoff.to_laravel()))
            .filter(last_running)
            .get()
            .await
            .map_err(models::db)?;
        rows.into_iter().map(JoinAttempt::try_from).collect()
    }

    async fn fail_attempt(&self, attempt: JoinAttemptId, steps: &[StepState], error: &JoinError) -> StoreResult<bool> {
        let done = JoinAttemptRow::query()
            .filter(JoinAttemptRow::id.eq(attempt.0))
            .filter(JoinAttemptRow::last_error.is_null())
            .update()
            .steps(Json(steps.to_vec()))
            .last_error(Some(error.clone()))
            .await
            .map_err(models::db)?;
        Ok(done == 1)
    }

    async fn update_attempt(
        &self,
        attempt: JoinAttemptId,
        machine: Option<MachineId>,
        steps: &[StepState],
        error: Option<&JoinError>,
    ) -> StoreResult<()> {
        let mut update = JoinAttemptRow::query()
            .filter(JoinAttemptRow::id.eq(attempt.0))
            .update()
            .steps(Json(steps.to_vec()))
            .last_error(error.cloned());
        // No machine keeps the one it has.
        if let Some(machine) = machine {
            update = update.machine_id(Some(machine));
        }
        let done = update.await.map_err(models::db)?;
        one_row(done)
    }
}
