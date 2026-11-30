use domain::{
    ids::{MachineId, PoolId, PoolUuid, TeamId},
    ipam,
    pools::{NewPool, Pool, PoolNetwork, PoolSettings, PoolSummary},
    store::{PoolStore, StoreError, StoreResult},
    time::Timestamp,
    types::Cidr,
};

use crate::{SqliteStore, db, one_row, unique};

/// Every column `Pool` reads.
const POOL: &str = "id, uuid, team_id, name, slug, description, mesh_cidr, wg_port, keepalive_secs, \
                    hub_machine_id, keys_rotated_at, created_at, deleted_at";

impl PoolStore for SqliteStore {
    async fn create_pool(&self, new: NewPool, now: Timestamp) -> StoreResult<Pool> {
        let mut tx = self.write_tx().await?;

        let range: Cidr = sqlx::query_scalar("select mesh_range from teams where id = ?")
            .bind(new.team_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        let taken: Vec<Cidr> =
            sqlx::query_scalar("select mesh_cidr from pools where team_id = ? and deleted_at is null")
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

        let pool = sqlx::query_as::<_, Pool>(&format!(
            "insert into pools (uuid, team_id, name, slug, description, mesh_cidr, created_at) \
             values (?, ?, ?, ?, ?, ?, ?) returning {POOL}"
        ))
        .bind(PoolUuid::new())
        .bind(new.team_id)
        .bind(new.name)
        .bind(new.slug)
        .bind(new.description)
        .bind(Cidr(slice))
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| unique(e, &[("pools.slug", "slug")]))?;

        tx.commit().await.map_err(db)?;
        Ok(pool)
    }

    async fn pool(&self, team: TeamId, uuid: PoolUuid) -> StoreResult<Pool> {
        sqlx::query_as(&format!("select {POOL} from pools where uuid = ? and team_id = ? and deleted_at is null"))
            .bind(uuid)
            .bind(team)
            .fetch_one(&self.pool)
            .await
            .map_err(db)
    }

    async fn pools(&self, team: TeamId) -> StoreResult<Vec<PoolSummary>> {
        sqlx::query_as(
            "select p.uuid, p.name, p.mesh_cidr, \
                    count(m.id) as machine_count, \
                    count(case when m.status = 'offline' then 1 end) as offline_count \
             from pools p \
             left join machines m on m.pool_id = p.id and m.removed_at is null \
             where p.team_id = ? and p.deleted_at is null \
             group by p.id \
             order by p.name, p.id",
        )
        .bind(team)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn pool_by_id(&self, pool: PoolId) -> StoreResult<Option<Pool>> {
        sqlx::query_as(&format!("select {POOL} from pools where id = ? and deleted_at is null"))
            .bind(pool)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn find_pool(&self, uuid: PoolUuid) -> StoreResult<Option<Pool>> {
        sqlx::query_as(&format!("select {POOL} from pools where uuid = ? and deleted_at is null"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn update_pool(&self, pool: PoolId, s: PoolSettings) -> StoreResult<()> {
        let done = sqlx::query(
            "update pools set name = ?, slug = ?, description = ?, wg_port = ?, keepalive_secs = ? \
             where id = ? and deleted_at is null",
        )
        .bind(s.name)
        .bind(s.slug)
        .bind(s.description)
        .bind(s.wg_port)
        .bind(s.keepalive_secs)
        .bind(pool)
        .execute(&self.pool)
        .await
        .map_err(|e| unique(e, &[("pools.slug", "slug")]))?;
        one_row(done.rows_affected())
    }

    async fn delete_pool(&self, pool: PoolId, now: Timestamp) -> StoreResult<()> {
        let mut tx = self.write_tx().await?;
        let machines: i64 =
            sqlx::query_scalar("select count(*) from machines where pool_id = ? and removed_at is null")
                .bind(pool)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
        if machines > 0 {
            return Err(StoreError::InUse("pool has machines"));
        }
        let done = sqlx::query("update pools set deleted_at = ? where id = ? and deleted_at is null")
            .bind(now)
            .bind(pool)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        one_row(done.rows_affected())?;
        tx.commit().await.map_err(db)
    }

    async fn set_hub(&self, pool: PoolId, machine: Option<MachineId>) -> StoreResult<()> {
        let done = sqlx::query(
            "update pools set hub_machine_id = ?1 \
             where id = ?2 and deleted_at is null \
               and (?1 is null or exists (select 1 from machines where id = ?1 and pool_id = ?2 and removed_at is null))",
        )
        .bind(machine)
        .bind(pool)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        one_row(done.rows_affected())
    }
}
