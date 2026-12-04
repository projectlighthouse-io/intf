use domain::{
    ids::{MachineId, PoolId, UserId},
    rollouts::{RolloutStatus, RolloutStep},
    store::{RolloutStore, StoreError, StoreResult},
    time::Timestamp,
};
use laravel::{
    db::{self, col},
    model::Model,
};

use crate::{
    SqliteStore,
    models::{self, AgentRollout as Step},
};

/// Steps matching `query`, as the domain has them.
async fn steps(query: db::Builder<Step>) -> StoreResult<Vec<RolloutStep>> {
    Ok(query.get().await.map_err(models::db)?.into_iter().map(RolloutStep::from).collect())
}

impl RolloutStore for SqliteStore {
    async fn start_rollout(
        &self,
        version: &str,
        machines: &[MachineId],
        by: UserId,
        now: Timestamp,
    ) -> StoreResult<u64> {
        self.in_app(async move {
            // SQLite's `INSERT OR IGNORE` would also skip a row that fails the table's version
            // CHECK, where the conflict alone should be skipped: refuse it here, as the table would.
            if !(1..=64).contains(&version.chars().count()) {
                return Err(StoreError::Db("CHECK failed: agent_rollouts.version is 1 to 64 characters".into()));
            }
            if machines.is_empty() {
                return Ok(0);
            }
            // One insert for every machine: all of them start, or none.
            let rows: Vec<db::Values> = machines
                .iter()
                .enumerate()
                .map(|(position, machine)| {
                    db::values! {
                        version: version,
                        machine_id: *machine,
                        position: i64::try_from(position).unwrap_or(i64::MAX),
                        created_by: by,
                        created_at: now.to_laravel(),
                    }
                })
                .collect();
            db::table(Step::META.table).insert_or_ignore(rows).await.map_err(models::db)
        })
        .await
    }

    async fn active_rollout_steps(&self) -> StoreResult<Vec<RolloutStep>> {
        self.in_app(async move {
            let active = Step::query()
                .filter(Step::status.is_in([RolloutStatus::Pending, RolloutStatus::Updating]))
                .select_column(Step::version);
            steps(Step::query().filter(Step::version.is_in(active)).order_by(Step::version).order_by(Step::position))
                .await
        })
        .await
    }

    async fn rollout_steps(&self, pool: PoolId, version: &str) -> StoreResult<Vec<RolloutStep>> {
        self.in_app(async move {
            let machines = db::table("machines").select(["id"]).filter(col("pool_id").eq(pool));
            steps(
                Step::query()
                    .filter(Step::machine_id.is_in(machines) & Step::version.eq(version))
                    .order_by(Step::position),
            )
            .await
        })
        .await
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
        self.in_app(async move {
            let finished = matches!(to, RolloutStatus::Done | RolloutStatus::RolledBack | RolloutStatus::Failed);
            let mut update = Step::query()
                .filter(Step::version.eq(version) & Step::machine_id.eq(machine) & Step::status.eq(from))
                .update()
                .status(to)
                .error(error.map(str::to_owned));
            if to == RolloutStatus::Updating {
                update = update.started_at(now);
            }
            if finished {
                update = update.finished_at(now);
            }
            Ok(update.await.map_err(models::db)? == 1)
        })
        .await
    }

    async fn stop_rollout(&self, version: &str, error: &str, now: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            Step::query()
                .filter(Step::version.eq(version) & Step::status.eq(RolloutStatus::Pending))
                .update()
                .status(RolloutStatus::Failed)
                .error(error)
                .finished_at(now)
                .await
                .map_err(models::db)
        })
        .await
    }
}
