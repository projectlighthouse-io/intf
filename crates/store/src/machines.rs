use domain::{
    ids::{MachineId, MachineUuid, PoolId},
    ipam,
    machines::{
        Machine, MachineEdit, MachineFacts, MachinePresence, MachineStatus, MachineWithPresence, NewMachine,
        PresenceUpdate,
    },
    store::{MachineStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
    types::{Cidr, IpAddress, Label, TokenHash},
};
use sqlx::FromRow;

use crate::{BeginWrite, SqliteStore, db, one_row, unique};

/// Every column `Machine` reads, prefixed for joins.
const MACHINE: &str = "m.id, m.uuid, m.pool_id, m.name, m.kind, m.status, m.note, m.location, m.mesh_ip, \
                       m.wg_public_key, m.joined_at, m.removed_at, m.created_by, m.created_at, m.maintenance_since, \
                       m.maintenance_until, m.maintenance_note, m.isolated";

/// The presence columns read alongside a machine. None clash with `machines` columns.
const PRESENCE: &str =
    "p.wg_endpoint, p.public_ip, p.behind_nat, p.last_handshake_at, p.last_seen_at, p.offline_since, p.updated_at";

/// Every column `MachineFacts` reads.
const FACTS: &str = "machine_id, arch, os, kernel, agent_version, cpu_cores, memory_bytes, disk_bytes, terminal_users, reported_at, \
     booted_at";

/// A machine joined with its presence row.
#[derive(FromRow)]
struct PresenceRow {
    #[sqlx(flatten)]
    machine: Machine,
    wg_endpoint: Option<domain::types::Endpoint>,
    public_ip: Option<IpAddress>,
    behind_nat: bool,
    last_handshake_at: Option<Timestamp>,
    last_seen_at: Option<Timestamp>,
    offline_since: Option<Timestamp>,
    #[sqlx(try_from = "Stamp")]
    updated_at: Timestamp,
}

fn with_presence(row: PresenceRow) -> MachineWithPresence {
    let presence = MachinePresence {
        machine_id: row.machine.id,
        wg_endpoint: row.wg_endpoint,
        public_ip: row.public_ip,
        behind_nat: row.behind_nat,
        last_handshake_at: row.last_handshake_at,
        last_seen_at: row.last_seen_at,
        offline_since: row.offline_since,
        updated_at: row.updated_at,
    };
    MachineWithPresence { machine: row.machine, presence }
}

impl MachineStore for SqliteStore {
    async fn add_machine(&self, new: NewMachine, now: Timestamp) -> StoreResult<Machine> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;

            let net: Cidr = sqlx::query_scalar("SELECT mesh_cidr FROM pools WHERE id = $1 AND deleted_at IS NULL")
                .bind(new.pool_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
            let taken: Vec<IpAddress> =
                sqlx::query_scalar("SELECT mesh_ip FROM machines WHERE pool_id = $1 AND removed_at IS NULL")
                    .bind(new.pool_id)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(db)?;
            let taken: Vec<_> = taken.into_iter().map(|ip| ip.0).collect();
            let ip = ipam::next_free_ip(net.0, &taken).ok_or(StoreError::PoolFull)?;

            let machine = sqlx::query_as::<_, Machine>(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO machines (uuid, pool_id, name, kind, mesh_ip, wg_public_key, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             RETURNING {}",
                MACHINE.replace("m.", "")
            )))
            .bind(MachineUuid::new())
            .bind(new.pool_id)
            .bind(&new.name)
            .bind(new.kind)
            .bind(IpAddress(ip))
            .bind(&new.wg_public_key)
            .bind(new.created_by)
            .bind(Stamp(now))
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                unique(
                    e,
                    &[
                        ("machines.name", "name"),
                        ("machines_pool_name", "name"),
                        ("machines.wg_public_key", "wg_public_key"),
                        ("machines_wg_public_key_key", "wg_public_key"),
                    ],
                )
            })?;

            sqlx::query("INSERT INTO machine_presence (machine_id, updated_at) VALUES ($1, $2)")
                .bind(machine.id)
                .bind(Stamp(now))
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            for label in &new.labels {
                sqlx::query("INSERT INTO machine_labels (machine_id, label) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(machine.id)
                    .bind(label)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }

            tx.commit().await.map_err(db)?;
            Ok(machine)
        })
    }

    async fn machine(&self, pool: PoolId, uuid: MachineUuid) -> StoreResult<Machine> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {MACHINE} FROM machines m WHERE m.uuid = $1 AND m.pool_id = $2 AND m.removed_at IS NULL"
            )))
            .bind(uuid)
            .bind(pool)
            .fetch_one(p)
            .await
            .map_err(db)
        })
    }

    async fn machines(&self, pool: PoolId) -> StoreResult<Vec<MachineWithPresence>> {
        run!(&self.pool, |p| {
            let rows = sqlx::query_as::<_, PresenceRow>(sqlx::AssertSqlSafe(&*format!(
                "SELECT {MACHINE}, {PRESENCE} \
             FROM machines m \
             JOIN machine_presence p ON p.machine_id = m.id \
             WHERE m.pool_id = $1 AND m.removed_at IS NULL \
             ORDER BY m.name"
            )))
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)?;
            Ok(rows.into_iter().map(with_presence).collect())
        })
    }

    async fn mesh_ips(&self, pool: PoolId) -> StoreResult<Vec<IpAddress>> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT mesh_ip FROM machines WHERE pool_id = $1 AND removed_at IS NULL")
                .bind(pool)
                .fetch_all(p)
                .await
                .map_err(db)
        })
    }

    async fn set_status(&self, machine: MachineId, status: MachineStatus, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE machines \
             SET status = $1, \
                 joined_at = CASE WHEN $1 = 'online' AND joined_at IS NULL THEN $2 ELSE joined_at END \
             WHERE id = $3 AND removed_at IS NULL",
            )
            .bind(status)
            .bind(now)
            .bind(machine)
            .execute(p)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn remove_machine(&self, machine: MachineId, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let done = sqlx::query(
                "UPDATE machines SET status = 'removed', removed_at = $1 WHERE id = $2 AND removed_at IS NULL",
            )
            .bind(now)
            .bind(machine)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())?;
            sqlx::query("UPDATE pools SET hub_machine_id = NULL WHERE hub_machine_id = $1")
                .bind(machine)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }

    async fn record_presence(&self, machine: MachineId, update: PresenceUpdate, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE machine_presence \
             SET wg_endpoint = $1, public_ip = $2, behind_nat = $3, last_handshake_at = $4, last_seen_at = $5, \
                 updated_at = $6 \
             WHERE machine_id = $7",
            )
            .bind(update.wg_endpoint)
            .bind(update.public_ip)
            .bind(update.behind_nat)
            .bind(update.last_handshake_at)
            .bind(now)
            .bind(Stamp(now))
            .bind(machine)
            .execute(p)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn mark_stale_offline(&self, cutoff: Timestamp) -> StoreResult<Vec<(MachineId, PoolId)>> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let gone: Vec<(MachineId, PoolId)> = sqlx::query_as(
                "UPDATE machines \
             SET status = 'offline' \
             WHERE status = 'online' \
               AND removed_at IS NULL \
               AND id IN (SELECT machine_id FROM machine_presence WHERE last_seen_at IS NULL OR last_seen_at < $1) \
             RETURNING id, pool_id",
            )
            .bind(cutoff)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
            for (machine, _) in &gone {
                sqlx::query("UPDATE machine_presence SET offline_since = last_seen_at WHERE machine_id = $1")
                    .bind(machine)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
            tx.commit().await.map_err(db)?;
            Ok(gone)
        })
    }

    async fn save_facts(&self, f: MachineFacts) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO machine_facts ({FACTS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             ON CONFLICT (machine_id) \
             DO UPDATE SET arch = excluded.arch, os = excluded.os, kernel = excluded.kernel, \
                 agent_version = excluded.agent_version, cpu_cores = excluded.cpu_cores, \
                 memory_bytes = excluded.memory_bytes, disk_bytes = excluded.disk_bytes, \
                 terminal_users = excluded.terminal_users, reported_at = excluded.reported_at, \
                 booted_at = excluded.booted_at"
            )))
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
            .execute(p)
            .await
            .map_err(db)?;
            Ok(())
        })
    }

    async fn find_machine(&self, uuid: MachineUuid) -> StoreResult<Option<Machine>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {MACHINE} FROM machines m WHERE m.uuid = $1 AND m.removed_at IS NULL"
            )))
            .bind(uuid)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn edit_machine(&self, machine: MachineId, edit: MachineEdit) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let done = sqlx::query(
                "UPDATE machines SET name = $1, note = $2, location = $3 WHERE id = $4 AND removed_at IS NULL",
            )
            .bind(&edit.name)
            .bind(&edit.note)
            .bind(&edit.location)
            .bind(machine)
            .execute(&mut *tx)
            .await
            .map_err(|e| unique(e, &[("machines.name", "name"), ("machines_pool_name", "name")]))?;
            one_row(done.rows_affected())?;
            sqlx::query("DELETE FROM machine_labels WHERE machine_id = $1")
                .bind(machine)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            for label in &edit.labels {
                sqlx::query("INSERT INTO machine_labels (machine_id, label) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(machine)
                    .bind(label)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
            tx.commit().await.map_err(db)
        })
    }

    async fn labels(&self, pool: PoolId) -> StoreResult<Vec<(MachineId, Label)>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT l.machine_id, l.label \
             FROM machine_labels l \
             JOIN machines m ON m.id = l.machine_id \
             WHERE m.pool_id = $1 AND m.removed_at IS NULL \
             ORDER BY l.machine_id, l.label",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn set_agent_secret(&self, machine: MachineId, hash: &TokenHash) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query("UPDATE machines SET agent_secret_hash = $1 WHERE id = $2 AND removed_at IS NULL")
                .bind(hash)
                .bind(machine)
                .execute(p)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn machine_by_agent_secret(&self, hash: &TokenHash) -> StoreResult<Option<Machine>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {MACHINE} FROM machines m WHERE m.agent_secret_hash = $1 AND m.removed_at IS NULL"
            )))
            .bind(hash)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn facts(&self, machine: MachineId) -> StoreResult<Option<MachineFacts>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!("SELECT {FACTS} FROM machine_facts WHERE machine_id = $1")))
                .bind(machine)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }

    async fn pool_of(&self, machine: MachineId) -> StoreResult<Option<PoolId>> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT pool_id FROM machines WHERE id = $1")
                .bind(machine)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }
}

impl domain::store::MaintenanceStore for SqliteStore {
    async fn set_maintenance(
        &self,
        machine: MachineId,
        maintenance: Option<domain::machines::Maintenance>,
        now: Timestamp,
    ) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = match &maintenance {
                Some(m) => sqlx::query(
                    "UPDATE machines \
                 SET maintenance_since = COALESCE(maintenance_since, $1), maintenance_until = $2, \
                     maintenance_note = $3, isolated = $4 \
                 WHERE id = $5 AND removed_at IS NULL",
                )
                .bind(now)
                .bind(m.until)
                .bind(&m.note)
                .bind(m.isolated)
                .bind(machine),
                None => sqlx::query(
                    "UPDATE machines \
                 SET maintenance_since = NULL, maintenance_until = NULL, maintenance_note = NULL, isolated = FALSE \
                 WHERE id = $1 AND removed_at IS NULL",
                )
                .bind(machine),
            }
            .execute(p)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn end_expired_maintenance(&self, now: Timestamp) -> StoreResult<Vec<(MachineId, PoolId)>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "UPDATE machines \
             SET maintenance_since = NULL, maintenance_until = NULL, maintenance_note = NULL, isolated = FALSE \
             WHERE maintenance_since IS NOT NULL AND maintenance_until <= $1 AND removed_at IS NULL \
             RETURNING id, pool_id",
            )
            .bind(now)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }
}
