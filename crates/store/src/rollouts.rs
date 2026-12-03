use domain::{
    ids::{MachineId, PoolId, UserId},
    rollouts::{RolloutStatus, RolloutStep},
    store::{RolloutStore, StoreResult},
    time::{Stamp, Timestamp},
};

use crate::{BeginWrite, SqliteStore, db};

/// Every column `RolloutStep` reads.
const STEP: &str = "version, machine_id, status, position, started_at, finished_at, error";

impl RolloutStore for SqliteStore {
    async fn start_rollout(
        &self,
        version: &str,
        machines: &[MachineId],
        by: UserId,
        now: Timestamp,
    ) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let mut added = 0;
            for (position, machine) in machines.iter().enumerate() {
                let done = sqlx::query(
                    "INSERT INTO agent_rollouts (version, machine_id, position, created_by, created_at) \
                 VALUES ($1, $2, $3, $4, $5) \
                 ON CONFLICT (version, machine_id) DO NOTHING",
                )
                .bind(version)
                .bind(machine)
                .bind(i64::try_from(position).unwrap_or(i64::MAX))
                .bind(by)
                .bind(Stamp(now))
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                added += done.rows_affected();
            }
            tx.commit().await.map_err(db)?;
            Ok(added)
        })
    }

    async fn active_rollout_steps(&self) -> StoreResult<Vec<RolloutStep>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {STEP} \
             FROM agent_rollouts \
             WHERE version IN (SELECT version FROM agent_rollouts WHERE status IN ('pending', 'updating')) \
             ORDER BY version, position"
            )))
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn rollout_steps(&self, pool: PoolId, version: &str) -> StoreResult<Vec<RolloutStep>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT r.version, r.machine_id, r.status, r.position, r.started_at, r.finished_at, r.error \
             FROM agent_rollouts r \
             JOIN machines m ON m.id = r.machine_id \
             WHERE m.pool_id = $1 AND r.version = $2 \
             ORDER BY r.position",
            )
            .bind(pool)
            .bind(version)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn move_rollout_step(
        &self,
        version: &str,
        machine: MachineId,
        from: RolloutStatus,
        to: RolloutStatus,
        error: Option<&str>,
        now: Timestamp,
    ) -> StoreResult<bool> {
        let finished = matches!(to, RolloutStatus::Done | RolloutStatus::RolledBack | RolloutStatus::Failed);
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE agent_rollouts \
             SET status = $1, error = $2, \
                 started_at = CASE WHEN $1 = 'updating' THEN $3 ELSE started_at END, \
                 finished_at = CASE WHEN $4 THEN $3 ELSE finished_at END \
             WHERE version = $5 AND machine_id = $6 AND status = $7",
            )
            .bind(to)
            .bind(error)
            .bind(now)
            .bind(finished)
            .bind(version)
            .bind(machine)
            .bind(from)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected() == 1)
        })
    }

    async fn stop_rollout(&self, version: &str, error: &str, now: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE agent_rollouts \
             SET status = 'failed', error = $1, finished_at = $2 \
             WHERE version = $3 AND status = 'pending'",
            )
            .bind(error)
            .bind(now)
            .bind(version)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected())
        })
    }
}
