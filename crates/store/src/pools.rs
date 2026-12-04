use domain::{
    ids::{MachineId, PoolId, PoolUuid, TeamId},
    ipam,
    pools::{NewPool, Pool, PoolNetwork, PoolSettings, PoolSummary},
    store::{PoolStore, StoreError, StoreResult},
    time::Timestamp,
    types::Cidr,
};
use laravel::db::{self, col};

use crate::{
    SqliteStore,
    models::{self, PoolRow, alive, corrupt},
    one_row as one,
};

/// The slug's unique index, as each database names it.
const SLUG: &[(&str, &str)] = &[("pools.slug", "slug"), ("pools_team_slug", "slug")];

/// A pool's switcher row: the pool and its machine counts.
#[derive(db::FromRow)]
struct SummaryRow {
    uuid: PoolUuid,
    name: String,
    mesh_cidr: String,
    machine_count: i64,
    offline_count: i64,
}

/// Live machines in `pool`.
fn machines_of(pool: PoolId) -> db::Builder {
    db::table("machines").filter(col("pool_id").eq(pool)).filter(col("removed_at").is_null())
}

impl PoolStore for SqliteStore {
    async fn create_pool(&self, new: NewPool, now: Timestamp) -> StoreResult<Pool> {
        let postgres = self.pool.is_postgres();
        // Reads the taken slices, then writes: SQLite's deferred transaction can lose the
        // write lock to another writer in between, so retry from the start when it does.
        let row = db::transaction_with_attempts(3, async move |_| {
            models::write_lock(postgres).await?;
            let Some(range) =
                db::table("teams").filter(col("id").eq(new.team_id)).value::<String>("mesh_range").await?
            else {
                return Ok(Err(StoreError::NotFound));
            };
            let taken: Vec<String> = PoolRow::query()
                .scope(alive)
                .filter(PoolRow::team_id.eq(new.team_id))
                .pluck(PoolRow::mesh_cidr)
                .await?;
            let slice = match allocate(&range, &taken, new.network) {
                Ok(slice) => slice,
                Err(e) => return Ok(Err(e)),
            };
            let row = PoolRow::create()
                .uuid(PoolUuid::new())
                .team_id(new.team_id)
                .name(new.name)
                .slug(String::from(new.slug))
                .description(new.description)
                .mesh_cidr(slice.to_string())
                .created_at(now.to_laravel())
                .await?;
            Ok(Ok(row))
        })
        .await
        .map_err(|e| models::unique(e, SLUG))??;
        row.try_into()
    }

    async fn pool(&self, team: TeamId, uuid: PoolUuid) -> StoreResult<Pool> {
        PoolRow::query()
            .scope(alive)
            .filter(PoolRow::uuid.eq(uuid))
            .filter(PoolRow::team_id.eq(team))
            .first_or_fail()
            .await
            .map_err(models::db)?
            .try_into()
    }

    async fn pools(&self, team: TeamId) -> StoreResult<Vec<PoolSummary>> {
        let rows: Vec<SummaryRow> = PoolRow::query()
            .scope(alive)
            .filter(PoolRow::team_id.eq(team))
            .left_join("machines", col("machines.pool_id").eq(col("pools.id")) & col("machines.removed_at").is_null())
            .select_column(col("pools.uuid"))
            .add_select([
                col("pools.name").into(),
                col("pools.mesh_cidr").into(),
                col("machines.id").count().alias("machine_count"),
                db::raw!("COUNT(CASE WHEN machines.status = 'offline' THEN 1 END)").alias("offline_count"),
            ])
            .group_by(["pools.id"])
            .order_by("pools.name")
            .order_by("pools.id")
            .get()
            .await
            .map_err(models::db)?;
        rows.into_iter()
            .map(|r| {
                Ok(PoolSummary {
                    uuid: r.uuid,
                    name: r.name,
                    mesh_cidr: r.mesh_cidr.try_into().map_err(corrupt("pools.mesh_cidr"))?,
                    machine_count: r.machine_count,
                    offline_count: r.offline_count,
                })
            })
            .collect()
    }

    async fn pool_by_id(&self, pool: PoolId) -> StoreResult<Option<Pool>> {
        let row = PoolRow::query().scope(alive).filter(PoolRow::id.eq(pool.0)).first().await.map_err(models::db)?;
        row.map(Pool::try_from).transpose()
    }

    async fn live_pools(&self) -> StoreResult<Vec<Pool>> {
        let rows = PoolRow::query().scope(alive).order_by(PoolRow::id.asc()).get().await.map_err(models::db)?;
        rows.into_iter().map(Pool::try_from).collect()
    }

    async fn find_pool(&self, uuid: PoolUuid) -> StoreResult<Option<Pool>> {
        let row = PoolRow::query().scope(alive).filter(PoolRow::uuid.eq(uuid)).first().await.map_err(models::db)?;
        row.map(Pool::try_from).transpose()
    }

    async fn update_pool(&self, pool: PoolId, s: PoolSettings) -> StoreResult<()> {
        let done = PoolRow::query()
            .scope(alive)
            .filter(PoolRow::id.eq(pool.0))
            .update()
            .name(s.name)
            .slug(String::from(s.slug))
            .description(s.description)
            .wg_port(i32::from(s.wg_port.0))
            .keepalive_secs(i64::from(s.keepalive_secs.0))
            .log_retention_days(s.log_retention_days)
            .await
            .map_err(|e| models::unique(e, SLUG))?;
        one(done)
    }

    async fn delete_pool(&self, pool: PoolId, now: Timestamp) -> StoreResult<()> {
        let postgres = self.pool.is_postgres();
        db::transaction_with_attempts(3, async move |_| {
            models::write_lock(postgres).await?;
            if machines_of(pool).count().await? > 0 {
                return Ok(Err(StoreError::InUse("pool has machines")));
            }
            let done =
                PoolRow::query().scope(alive).filter(PoolRow::id.eq(pool.0)).update().deleted_at(Some(now)).await?;
            Ok(one(done))
        })
        .await
        .map_err(models::db)?
    }

    async fn set_hub(&self, pool: PoolId, machine: Option<MachineId>) -> StoreResult<()> {
        // The hub must be a live machine of the pool; clearing it always works.
        let done = PoolRow::query()
            .scope(alive)
            .filter(PoolRow::id.eq(pool.0))
            .filter(machine.map(|m| db::exists(machines_of(pool).filter(col("id").eq(m)))))
            .update()
            .hub_machine_id(machine)
            .await
            .map_err(models::db)?;
        one(done)
    }
}

/// The slice a new pool gets from the team's `range`, given the live pools' slices.
fn allocate(range: &str, taken: &[String], network: PoolNetwork) -> StoreResult<Cidr> {
    let range = Cidr::try_from(range.to_owned()).map_err(corrupt("teams.mesh_range"))?;
    let taken = taken
        .iter()
        .map(|c| Cidr::try_from(c.clone()).map(|c| c.0))
        .collect::<Result<Vec<_>, _>>()
        .map_err(corrupt("pools.mesh_cidr"))?;
    match network {
        PoolNetwork::Next { prefix_len } => {
            ipam::next_free_cidr(range.0, prefix_len, &taken).map(Cidr).ok_or(StoreError::RangeFull)
        }
        PoolNetwork::Exactly(net) if taken.iter().any(|t| ipam::overlaps(*t, net.0)) => {
            Err(StoreError::Taken("mesh_cidr"))
        }
        PoolNetwork::Exactly(net) => Ok(net),
    }
}
