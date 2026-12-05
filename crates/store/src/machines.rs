use domain::{
    ids::{MachineId, MachineUuid, PoolId},
    ipam,
    machines::{Machine, MachineEdit, MachineFacts, MachineStatus, MachineWithPresence, NewMachine, PresenceUpdate},
    store::{MachineStore, StoreError, StoreResult},
    time::Timestamp,
    types::{Cidr, IpAddress, Label, TokenHash},
};
use laravel::{
    db::{self, col},
    model::{Model, row},
};

use crate::{
    SqliteStore,
    models::{
        self,
        machines::{self as m, parse},
    },
    one_row,
};

/// One row per label, duplicates dropped (the old `ON CONFLICT DO NOTHING`).
fn label_rows(machine: i64, labels: &[Label]) -> Vec<m::MachineLabelRow> {
    let mut labels: Vec<String> = labels.iter().map(ToString::to_string).collect();
    labels.sort();
    labels.dedup();
    labels.into_iter().map(|label| row!(m::MachineLabel { machine_id: machine, label })).collect()
}

/// Machines that are online but haven't been seen since `cutoff`.
fn stale(cutoff: Timestamp) -> db::Builder {
    m::MachinePresence::query()
        .filter(m::MachinePresence::last_seen_at.is_null() | m::MachinePresence::last_seen_at.lt(cutoff))
        .select_column(m::MachinePresence::machine_id)
}

impl MachineStore for SqliteStore {
    async fn add_machine(&self, new: NewMachine, now: Timestamp) -> StoreResult<Machine> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            let machine = db::transaction(async move |_| {
                // Before reading: this transaction then reads the addresses every earlier join
                // took, and no other join can take one until it commits.
                models::write_lock(postgres).await?;
                let net: Option<String> = db::table("pools")
                    .filter(col("id").eq(new.pool_id) & col("deleted_at").is_null())
                    .value("mesh_cidr")
                    .await?;
                let net = net.ok_or_else(|| m::refuse(StoreError::NotFound))?;
                let net: Cidr = parse("mesh_cidr", &net).map_err(m::refuse)?;
                let taken = m::Machine::query()
                    .filter(m::Machine::pool_id.eq(new.pool_id) & m::Machine::removed_at.is_null())
                    .pluck(m::Machine::mesh_ip)
                    .await?;
                let taken = taken
                    .iter()
                    .map(|ip| parse::<IpAddress>("mesh_ip", ip).map(|ip| ip.0))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(m::refuse)?;
                let ip = ipam::next_free_ip(net.0, &taken).ok_or_else(|| m::refuse(StoreError::PoolFull))?;

                let machine = m::Machine::create()
                    .uuid(MachineUuid::new())
                    .pool_id(new.pool_id)
                    .name(new.name.to_string())
                    .kind(new.kind)
                    .mesh_ip(IpAddress(ip).to_string())
                    .wg_public_key(new.wg_public_key.to_string())
                    .created_by(new.created_by)
                    .created_at(now.to_laravel())
                    .await
                    .map_err(|e| {
                        m::refuse(m::unique(
                            e,
                            &[
                                ("machines.name", "name"),
                                ("machines_pool_id_name_unique", "name"),
                                ("machines.wg_public_key", "wg_public_key"),
                                ("machines_wg_public_key_unique", "wg_public_key"),
                            ],
                        ))
                    })?;
                m::MachinePresence::insert([row!(m::MachinePresence {
                    machine_id: machine.id,
                    updated_at: now.to_laravel()
                })])
                .await?;
                m::MachineLabel::insert(label_rows(machine.id, &new.labels)).await?;
                Ok(machine)
            })
            .await
            .map_err(m::store_error)?;
            machine.try_into()
        })
        .await
    }

    async fn machine(&self, pool: PoolId, uuid: MachineUuid) -> StoreResult<Machine> {
        self.in_app(async move {
            m::Machine::query()
                .filter(m::Machine::uuid.eq(uuid) & m::Machine::pool_id.eq(pool) & m::Machine::removed_at.is_null())
                .first()
                .await
                .map_err(models::db)?
                .ok_or(StoreError::NotFound)?
                .try_into()
        })
        .await
    }

    async fn machines(&self, pool: PoolId) -> StoreResult<Vec<MachineWithPresence>> {
        self.in_app(async move {
            let rows = m::with_presence()
                .filter(m::Machine::pool_id.eq(pool) & m::Machine::removed_at.is_null())
                .order_by(col("machines.name"))
                .get::<m::WithPresence>()
                .await
                .map_err(models::db)?;
            m::all(rows)
        })
        .await
    }

    async fn mesh_ips(&self, pool: PoolId) -> StoreResult<Vec<IpAddress>> {
        self.in_app(async move {
            let ips = m::Machine::query()
                .filter(m::Machine::pool_id.eq(pool) & m::Machine::removed_at.is_null())
                .pluck(m::Machine::mesh_ip)
                .await
                .map_err(models::db)?;
            ips.iter().map(|ip| parse("mesh_ip", ip)).collect()
        })
        .await
    }

    async fn set_status(&self, machine: MachineId, status: MachineStatus, now: Timestamp) -> StoreResult<()> {
        self.in_app(async move {
            let mut values = db::values! { status: status };
            if status == MachineStatus::Online {
                values = values.set("joined_at", db::raw!("COALESCE(joined_at, {now})"));
            }
            let done = m::Machine::query()
                .filter(m::Machine::id.eq(machine.0) & m::Machine::removed_at.is_null())
                .update_values(values)
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn remove_machine(&self, machine: MachineId, now: Timestamp) -> StoreResult<()> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            let done = db::transaction(async move |_| {
                models::write_lock(postgres).await?;
                let done = m::Machine::query()
                    .filter(m::Machine::id.eq(machine.0) & m::Machine::removed_at.is_null())
                    .update()
                    .status(MachineStatus::Removed)
                    .removed_at(Some(now))
                    .await?;
                if done == 0 {
                    return Ok(0);
                }
                db::table("pools")
                    .filter(col("hub_machine_id").eq(machine))
                    .update(db::values! { hub_machine_id: None::<MachineId> })
                    .await?;
                Ok(done)
            })
            .await
            .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn record_presence(&self, machine: MachineId, update: PresenceUpdate, now: Timestamp) -> StoreResult<()> {
        self.in_app(async move {
            let done = m::MachinePresence::query()
                .filter(m::MachinePresence::machine_id.eq(machine.0))
                .update()
                .wg_endpoint(update.wg_endpoint.map(|e| e.to_string()))
                .public_ip(update.public_ip.map(|ip| ip.to_string()))
                .behind_nat(update.behind_nat)
                .last_handshake_at(update.last_handshake_at)
                .last_seen_at(Some(now))
                .updated_at(now.to_laravel())
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn mark_stale_offline(&self, cutoff: Timestamp) -> StoreResult<Vec<(MachineId, PoolId)>> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            db::transaction(async move |_| {
                models::write_lock(postgres).await?;
                let online = || {
                    m::Machine::query()
                        .filter(m::Machine::status.eq(MachineStatus::Online) & m::Machine::removed_at.is_null())
                        .filter(m::Machine::id.is_in(stale(cutoff)))
                };
                // Stamp each going machine's last heartbeat, then read which they were, then mark
                // them offline.
                m::MachinePresence::query()
                    .filter(m::MachinePresence::machine_id.is_in(online().select_column(m::Machine::id)))
                    .update_values(db::values! { offline_since: col("last_seen_at"), updated_at: col("updated_at") })
                    .await?;
                let gone: Vec<(MachineId, PoolId)> =
                    online().select_column(m::Machine::id).add_select([m::Machine::pool_id]).get().await?;
                if !gone.is_empty() {
                    m::Machine::query()
                        .filter(m::Machine::id.is_in(gone.iter().map(|(id, _)| id.0)))
                        .update()
                        .status(MachineStatus::Offline)
                        .await?;
                }
                Ok(gone)
            })
            .await
            .map_err(models::db)
        })
        .await
    }

    async fn save_facts(&self, f: MachineFacts) -> StoreResult<()> {
        self.in_app(async move {
            // The model's own `upsert` takes at most six update columns as a typed tuple; the
            // table query's takes names.
            db::table(m::MachineFacts::META.table)
                .upsert(
                    db::values! {
                        machine_id: f.machine_id.0,
                        arch: f.arch,
                        os: f.os,
                        kernel: f.kernel,
                        agent_version: f.agent_version.map(|v| v.to_string()),
                        cpu_cores: f.cpu_cores,
                        memory_bytes: f.memory_bytes.map(|b| b.0),
                        disk_bytes: f.disk_bytes.map(|b| b.0),
                        terminal_users: f.terminal_users,
                        reported_at: f.reported_at,
                        booted_at: f.booted_at,
                    },
                    // A name: a typed column is written qualified, which Postgres refuses here.
                    ["machine_id"],
                    [
                        "arch",
                        "os",
                        "kernel",
                        "agent_version",
                        "cpu_cores",
                        "memory_bytes",
                        "disk_bytes",
                        "terminal_users",
                        "reported_at",
                        "booted_at",
                    ],
                )
                .await
                .map_err(models::db)?;
            Ok(())
        })
        .await
    }

    async fn find_machine(&self, uuid: MachineUuid) -> StoreResult<Option<Machine>> {
        self.in_app(async move {
            m::Machine::query()
                .filter(m::Machine::uuid.eq(uuid) & m::Machine::removed_at.is_null())
                .first()
                .await
                .map_err(models::db)?
                .map(TryInto::try_into)
                .transpose()
        })
        .await
    }

    async fn edit_machine(&self, machine: MachineId, edit: MachineEdit) -> StoreResult<()> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            db::transaction(async move |_| {
                models::write_lock(postgres).await?;
                let done = m::Machine::query()
                    .filter(m::Machine::id.eq(machine.0) & m::Machine::removed_at.is_null())
                    .update()
                    .name(edit.name.to_string())
                    .note(edit.note.clone())
                    .location(edit.location.clone())
                    .await
                    .map_err(|e| {
                        m::refuse(m::unique(e, &[("machines.name", "name"), ("machines_pool_id_name_unique", "name")]))
                    })?;
                one_row(done).map_err(m::refuse)?;
                m::MachineLabel::query().filter(m::MachineLabel::machine_id.eq(machine.0)).delete().await?;
                m::MachineLabel::insert(label_rows(machine.0, &edit.labels)).await?;
                Ok(())
            })
            .await
            .map_err(m::store_error)
        })
        .await
    }

    async fn labels(&self, pool: PoolId) -> StoreResult<Vec<(MachineId, Label)>> {
        self.in_app(async move {
            // A subquery, not a join: a model query with a join selects `*`, and `machines.id`
            // would then be read as the label's `id`.
            let machines = m::Machine::query()
                .filter(m::Machine::pool_id.eq(pool) & m::Machine::removed_at.is_null())
                .select_column(m::Machine::id);
            let labels = m::MachineLabel::query()
                .filter(m::MachineLabel::machine_id.is_in(machines))
                .order_by(m::MachineLabel::machine_id)
                .order_by(m::MachineLabel::label)
                .get()
                .await
                .map_err(models::db)?;
            m::all(labels)
        })
        .await
    }

    async fn set_agent_secret(&self, machine: MachineId, hash: &TokenHash) -> StoreResult<()> {
        self.in_app(async move {
            let done = m::Machine::query()
                .filter(m::Machine::id.eq(machine.0) & m::Machine::removed_at.is_null())
                .update()
                .agent_secret_hash(Some(hash.0.clone()))
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn machine_by_agent_secret(&self, hash: &TokenHash) -> StoreResult<Option<Machine>> {
        self.in_app(async move {
            m::Machine::query()
                .filter(m::Machine::agent_secret_hash.eq(hash.0.clone()) & m::Machine::removed_at.is_null())
                .first()
                .await
                .map_err(models::db)?
                .map(TryInto::try_into)
                .transpose()
        })
        .await
    }

    async fn facts(&self, machine: MachineId) -> StoreResult<Option<MachineFacts>> {
        self.in_app(async move {
            m::MachineFacts::find(machine.0).await.map_err(models::db)?.map(TryInto::try_into).transpose()
        })
        .await
    }

    async fn pool_of(&self, machine: MachineId) -> StoreResult<Option<PoolId>> {
        self.in_app(async move {
            m::Machine::query()
                .filter(m::Machine::id.eq(machine.0))
                .value(m::Machine::pool_id)
                .await
                .map_err(models::db)
        })
        .await
    }
}

impl domain::store::MaintenanceStore for SqliteStore {
    async fn set_maintenance(
        &self,
        machine: MachineId,
        maintenance: Option<domain::machines::Maintenance>,
        now: Timestamp,
    ) -> StoreResult<()> {
        self.in_app(async move {
            let values = match maintenance {
                Some(w) => db::values! {
                    maintenance_since: db::raw!("COALESCE(maintenance_since, {now})"),
                    maintenance_until: w.until,
                    maintenance_note: w.note,
                    isolated: w.isolated,
                },
                None => db::values! {
                    maintenance_since: None::<Timestamp>,
                    maintenance_until: None::<Timestamp>,
                    maintenance_note: None::<String>,
                    isolated: false,
                },
            };
            let done = m::Machine::query()
                .filter(m::Machine::id.eq(machine.0) & m::Machine::removed_at.is_null())
                .update_values(values)
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn end_expired_maintenance(&self, now: Timestamp) -> StoreResult<Vec<(MachineId, PoolId)>> {
        // SQL on Laravel's connection (crates/store/RAW_SQL.md): one `UPDATE … RETURNING` ends
        // the windows and says which machines it ended, so a window can't end twice or be
        // missed between a read and the write. A model mass update returns only a count.
        self.in_app(async move {
            db::query!(
                "UPDATE machines \
                 SET maintenance_since = NULL, maintenance_until = NULL, maintenance_note = NULL, isolated = FALSE \
                 WHERE maintenance_since IS NOT NULL AND maintenance_until <= {now} AND removed_at IS NULL \
                 RETURNING id, pool_id"
            )
            .update_returning_all_as::<(MachineId, PoolId)>()
            .await
            .map_err(models::db)
        })
        .await
    }
}
