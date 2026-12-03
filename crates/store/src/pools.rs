use domain::{
    ids::{MachineId, PoolId, PoolUuid, TeamId},
    ipam,
    pools::{NewPool, Pool, PoolNetwork, PoolSettings, PoolSummary},
    store::{PoolStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
    types::Cidr,
};

use crate::{BeginWrite, SqliteStore, db, one_row, unique};

/// Every column `Pool` reads.
const POOL: &str = "id, uuid, team_id, name, slug, description, mesh_cidr, wg_port, keepalive_secs, \
                    hub_machine_id, access_mode, log_retention_days, keys_rotated_at, created_at, deleted_at";

impl PoolStore for SqliteStore {
    async fn create_pool(&self, new: NewPool, now: Timestamp) -> StoreResult<Pool> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;

            let range: Cidr = sqlx::query_scalar("SELECT mesh_range FROM teams WHERE id = $1")
                .bind(new.team_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
            let taken: Vec<Cidr> =
                sqlx::query_scalar("SELECT mesh_cidr FROM pools WHERE team_id = $1 AND deleted_at IS NULL")
                    .bind(new.team_id)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(db)?;
            let taken: Vec<_> = taken.into_iter().map(|c| c.0).collect();
            let slice = match new.network {
                PoolNetwork::Next { prefix_len } => {
                    ipam::next_free_cidr(range.0, prefix_len, &taken).ok_or(StoreError::RangeFull)?
                }
                PoolNetwork::Exactly(net) if taken.iter().any(|t| ipam::overlaps(*t, net.0)) => {
                    return Err(StoreError::Taken("mesh_cidr"));
                }
                PoolNetwork::Exactly(net) => net.0,
            };

            let pool = sqlx::query_as::<_, Pool>(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO pools (uuid, team_id, name, slug, description, mesh_cidr, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             RETURNING {POOL}"
            )))
            .bind(PoolUuid::new())
            .bind(new.team_id)
            .bind(new.name)
            .bind(new.slug)
            .bind(new.description)
            .bind(Cidr(slice))
            .bind(Stamp(now))
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| unique(e, &[("pools.slug", "slug"), ("pools_team_slug", "slug")]))?;

            tx.commit().await.map_err(db)?;
            Ok(pool)
        })
    }

    async fn pool(&self, team: TeamId, uuid: PoolUuid) -> StoreResult<Pool> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {POOL} FROM pools WHERE uuid = $1 AND team_id = $2 AND deleted_at IS NULL"
            )))
            .bind(uuid)
            .bind(team)
            .fetch_one(p)
            .await
            .map_err(db)
        })
    }

    async fn pools(&self, team: TeamId) -> StoreResult<Vec<PoolSummary>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
            "SELECT p.uuid, p.name, p.mesh_cidr, COUNT(m.id) AS machine_count, COUNT(CASE WHEN m.status = 'offline' THEN 1 END) AS offline_count \
             FROM pools p \
             LEFT \
             JOIN machines m ON m.pool_id = p.id AND m.removed_at IS NULL \
             WHERE p.team_id = $1 AND p.deleted_at IS NULL \
             GROUP BY p.id \
             ORDER BY p.name, p.id",
        )
        .bind(team)
        .fetch_all(p)
        .await
        .map_err(db)
        })
    }

    async fn pool_by_id(&self, pool: PoolId) -> StoreResult<Option<Pool>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {POOL} FROM pools WHERE id = $1 AND deleted_at IS NULL"
            )))
            .bind(pool)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn live_pools(&self) -> StoreResult<Vec<Pool>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {POOL} FROM pools WHERE deleted_at IS NULL ORDER BY id"
            )))
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn find_pool(&self, uuid: PoolUuid) -> StoreResult<Option<Pool>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {POOL} FROM pools WHERE uuid = $1 AND deleted_at IS NULL"
            )))
            .bind(uuid)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn update_pool(&self, pool: PoolId, s: PoolSettings) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE pools \
             SET name = $1, slug = $2, description = $3, wg_port = $4, keepalive_secs = $5, log_retention_days = $6 \
             WHERE id = $7 AND deleted_at IS NULL",
            )
            .bind(s.name)
            .bind(s.slug)
            .bind(s.description)
            .bind(s.wg_port)
            .bind(s.keepalive_secs)
            .bind(s.log_retention_days)
            .bind(pool)
            .execute(p)
            .await
            .map_err(|e| unique(e, &[("pools.slug", "slug"), ("pools_team_slug", "slug")]))?;
            one_row(done.rows_affected())
        })
    }

    async fn delete_pool(&self, pool: PoolId, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let machines: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM machines WHERE pool_id = $1 AND removed_at IS NULL")
                    .bind(pool)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(db)?;
            if machines > 0 {
                return Err(StoreError::InUse("pool has machines"));
            }
            let done = sqlx::query("UPDATE pools SET deleted_at = $1 WHERE id = $2 AND deleted_at IS NULL")
                .bind(now)
                .bind(pool)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())?;
            tx.commit().await.map_err(db)
        })
    }

    async fn set_hub(&self, pool: PoolId, machine: Option<MachineId>) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
            "UPDATE pools \
             SET hub_machine_id = $1 \
             WHERE id = $2 \
               AND deleted_at IS NULL \
               AND ($1 IS NULL OR EXISTS (SELECT 1 FROM machines WHERE id = $1 AND pool_id = $2 AND removed_at IS NULL))",
        )
        .bind(machine)
        .bind(pool)
        .execute(p)
        .await
        .map_err(db)?;
            one_row(done.rows_affected())
        })
    }
}
