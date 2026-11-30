use domain::{
    ids::{MachineId, MachineUuid, PoolId},
    ipam,
    machines::{
        Machine, MachineEdit, MachineFacts, MachinePresence, MachineStatus, MachineWithPresence, NewMachine,
        PresenceUpdate,
    },
    store::{MachineStore, StoreError, StoreResult},
    time::Timestamp,
    types::{Cidr, IpAddress, Label, TokenHash},
};
use sqlx::{FromRow, Row, sqlite::SqliteRow};

use crate::{SqliteStore, db, one_row, unique};

/// Every column `Machine` reads, prefixed for joins.
const MACHINE: &str = "m.id, m.uuid, m.pool_id, m.name, m.kind, m.status, m.note, m.location, m.mesh_ip, \
                       m.wg_public_key, m.joined_at, m.removed_at, m.created_by, m.created_at";

/// The presence columns read alongside a machine. None clash with `machines` columns.
const PRESENCE: &str =
    "p.wg_endpoint, p.public_ip, p.behind_nat, p.last_handshake_at, p.last_seen_at, p.offline_since, p.updated_at";

/// Every column `MachineFacts` reads.
const FACTS: &str = "machine_id, arch, os, kernel, agent_version, cpu_cores, memory_bytes, disk_bytes, terminal_users, reported_at, \
     booted_at";

fn with_presence(row: &SqliteRow) -> Result<MachineWithPresence, sqlx::Error> {
    let machine = Machine::from_row(row)?;
    let presence = MachinePresence {
        machine_id: machine.id,
        wg_endpoint: row.try_get("wg_endpoint")?,
        public_ip: row.try_get("public_ip")?,
        behind_nat: row.try_get("behind_nat")?,
        last_handshake_at: row.try_get("last_handshake_at")?,
        last_seen_at: row.try_get("last_seen_at")?,
        offline_since: row.try_get("offline_since")?,
        updated_at: row.try_get("updated_at")?,
    };
    Ok(MachineWithPresence { machine, presence })
}

impl MachineStore for SqliteStore {
    async fn add_machine(&self, new: NewMachine, now: Timestamp) -> StoreResult<Machine> {
        let mut tx = self.write_tx().await?;

        let net: Cidr = sqlx::query_scalar("select mesh_cidr from pools where id = ? and deleted_at is null")
            .bind(new.pool_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        let taken: Vec<IpAddress> =
            sqlx::query_scalar("select mesh_ip from machines where pool_id = ? and removed_at is null")
                .bind(new.pool_id)
                .fetch_all(&mut *tx)
                .await
                .map_err(db)?;
        let taken: Vec<_> = taken.into_iter().map(|ip| ip.0).collect();
        let ip = ipam::next_free_ip(net.0, &taken).ok_or(StoreError::PoolFull)?;

        let machine = sqlx::query_as::<_, Machine>(&format!(
            "insert into machines (uuid, pool_id, name, kind, mesh_ip, wg_public_key, created_by, created_at) \
             values (?, ?, ?, ?, ?, ?, ?, ?) returning {}",
            MACHINE.replace("m.", "")
        ))
        .bind(MachineUuid::new())
        .bind(new.pool_id)
        .bind(&new.name)
        .bind(new.kind)
        .bind(IpAddress(ip))
        .bind(&new.wg_public_key)
        .bind(new.created_by)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| unique(e, &[("machines.name", "name"), ("machines.wg_public_key", "wg_public_key")]))?;

        sqlx::query("insert into machine_presence (machine_id, updated_at) values (?, ?)")
            .bind(machine.id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        for label in &new.labels {
            sqlx::query("insert or ignore into machine_labels (machine_id, label) values (?, ?)")
                .bind(machine.id)
                .bind(label)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }

        tx.commit().await.map_err(db)?;
        Ok(machine)
    }

    async fn machine(&self, pool: PoolId, uuid: MachineUuid) -> StoreResult<Machine> {
        sqlx::query_as(&format!(
            "select {MACHINE} from machines m where m.uuid = ? and m.pool_id = ? and m.removed_at is null"
        ))
        .bind(uuid)
        .bind(pool)
        .fetch_one(&self.pool)
        .await
        .map_err(db)
    }

    async fn machines(&self, pool: PoolId) -> StoreResult<Vec<MachineWithPresence>> {
        let rows = sqlx::query(&format!(
            "select {MACHINE}, {PRESENCE} from machines m \
             join machine_presence p on p.machine_id = m.id \
             where m.pool_id = ? and m.removed_at is null \
             order by m.name"
        ))
        .bind(pool)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        rows.iter().map(with_presence).collect::<Result<_, _>>().map_err(db)
    }

    async fn mesh_ips(&self, pool: PoolId) -> StoreResult<Vec<IpAddress>> {
        sqlx::query_scalar("select mesh_ip from machines where pool_id = ? and removed_at is null")
            .bind(pool)
            .fetch_all(&self.pool)
            .await
            .map_err(db)
    }

    async fn set_status(&self, machine: MachineId, status: MachineStatus, now: Timestamp) -> StoreResult<()> {
        let done = sqlx::query(
            "update machines set status = ?1, \
                    joined_at = case when ?1 = 'online' and joined_at is null then ?2 else joined_at end \
             where id = ?3 and removed_at is null",
        )
        .bind(status)
        .bind(now)
        .bind(machine)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        one_row(done.rows_affected())
    }

    async fn remove_machine(&self, machine: MachineId, now: Timestamp) -> StoreResult<()> {
        let mut tx = self.write_tx().await?;
        let done =
            sqlx::query("update machines set status = 'removed', removed_at = ? where id = ? and removed_at is null")
                .bind(now)
                .bind(machine)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        one_row(done.rows_affected())?;
        sqlx::query("update pools set hub_machine_id = null where hub_machine_id = ?")
            .bind(machine)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)
    }

    async fn record_presence(&self, machine: MachineId, update: PresenceUpdate, now: Timestamp) -> StoreResult<()> {
        let done = sqlx::query(
            "update machine_presence set wg_endpoint = ?, public_ip = ?, behind_nat = ?, \
                    last_handshake_at = ?, last_seen_at = ?, updated_at = ? \
             where machine_id = ?",
        )
        .bind(update.wg_endpoint)
        .bind(update.public_ip)
        .bind(update.behind_nat)
        .bind(update.last_handshake_at)
        .bind(now)
        .bind(now)
        .bind(machine)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        one_row(done.rows_affected())
    }

    async fn mark_stale_offline(&self, cutoff: Timestamp) -> StoreResult<Vec<(MachineId, PoolId)>> {
        let mut tx = self.write_tx().await?;
        let gone: Vec<(MachineId, PoolId)> = sqlx::query_as(
            "UPDATE machines SET status = 'offline' \
             WHERE status = 'online' AND removed_at IS NULL \
               AND id IN (SELECT machine_id FROM machine_presence \
                          WHERE last_seen_at IS NULL OR last_seen_at < ?) \
             RETURNING id, pool_id",
        )
        .bind(cutoff)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        for (machine, _) in &gone {
            sqlx::query("UPDATE machine_presence SET offline_since = last_seen_at WHERE machine_id = ?")
                .bind(machine)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
        tx.commit().await.map_err(db)?;
        Ok(gone)
    }

    async fn save_facts(&self, f: MachineFacts) -> StoreResult<()> {
        sqlx::query(&format!(
            "insert into machine_facts ({FACTS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             on conflict (machine_id) do update set \
                arch = excluded.arch, os = excluded.os, kernel = excluded.kernel, \
                agent_version = excluded.agent_version, cpu_cores = excluded.cpu_cores, \
                memory_bytes = excluded.memory_bytes, disk_bytes = excluded.disk_bytes, \
                terminal_users = excluded.terminal_users, \
                reported_at = excluded.reported_at, booted_at = excluded.booted_at"
        ))
        .bind(f.machine_id)
        .bind(f.arch)
        .bind(f.os)
        .bind(f.kernel)
        .bind(f.agent_version)
        .bind(f.cpu_cores)
        .bind(f.memory_bytes)
        .bind(f.disk_bytes)
        .bind(f.terminal_users)
        .bind(f.reported_at)
        .bind(f.booted_at)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    async fn find_machine(&self, uuid: MachineUuid) -> StoreResult<Option<Machine>> {
        sqlx::query_as(&format!("select {MACHINE} from machines m where m.uuid = ? and m.removed_at is null"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn edit_machine(&self, machine: MachineId, edit: MachineEdit) -> StoreResult<()> {
        let mut tx = self.write_tx().await?;
        let done =
            sqlx::query("update machines set name = ?, note = ?, location = ? where id = ? and removed_at is null")
                .bind(&edit.name)
                .bind(&edit.note)
                .bind(&edit.location)
                .bind(machine)
                .execute(&mut *tx)
                .await
                .map_err(|e| unique(e, &[("machines.name", "name")]))?;
        one_row(done.rows_affected())?;
        sqlx::query("delete from machine_labels where machine_id = ?")
            .bind(machine)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        for label in &edit.labels {
            sqlx::query("insert or ignore into machine_labels (machine_id, label) values (?, ?)")
                .bind(machine)
                .bind(label)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    async fn labels(&self, pool: PoolId) -> StoreResult<Vec<(MachineId, Label)>> {
        sqlx::query_as(
            "select l.machine_id, l.label from machine_labels l \
             join machines m on m.id = l.machine_id \
             where m.pool_id = ? and m.removed_at is null \
             order by l.machine_id, l.label",
        )
        .bind(pool)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn set_agent_secret(&self, machine: MachineId, hash: &TokenHash) -> StoreResult<()> {
        let done = sqlx::query("update machines set agent_secret_hash = ? where id = ? and removed_at is null")
            .bind(hash)
            .bind(machine)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        one_row(done.rows_affected())
    }

    async fn machine_by_agent_secret(&self, hash: &TokenHash) -> StoreResult<Option<Machine>> {
        sqlx::query_as(&format!(
            "select {MACHINE} from machines m where m.agent_secret_hash = ? and m.removed_at is null"
        ))
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)
    }

    async fn facts(&self, machine: MachineId) -> StoreResult<Option<MachineFacts>> {
        sqlx::query_as(&format!("select {FACTS} from machine_facts where machine_id = ?"))
            .bind(machine)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }
}
