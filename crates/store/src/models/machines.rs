//! `machines`, `machine_presence`, `machine_facts` and `machine_labels`: a machine, its
//! heartbeat, what its agent reports, and its labels.
//!
//! Columns holding a checked text type from `domain::types` (`MachineName`, `IpAddress`,
//! `WgPublicKey`, `Endpoint`, `AgentVersion`, `Label`) are `String` here and parsed in
//! `TryFrom`, as their sqlx `Decode` parses them; a value that doesn't parse is
//! `StoreError::Corrupt`.

use std::str::FromStr;

use domain::{
    ids::{MachineId, MachineUuid, PoolId, UserId},
    machines::{Arch, MachineKind, MachineStatus},
    store::StoreError,
    time::Timestamp,
    types::Bytes,
};
use laravel::{
    db::{self, AnyRow, FromRow, Json},
    model::{BelongsTo, Model, model},
};

/// One machine in a pool. Removed machines keep their row (`removed_at`).
#[model(table = "machines", route_key = "uuid")]
pub(crate) struct Machine {
    pub id: i64,
    pub uuid: MachineUuid,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub name: String,
    pub kind: MachineKind,
    #[default]
    pub status: MachineStatus,
    pub note: Option<String>,
    pub location: Option<String>,
    pub mesh_ip: String,
    pub wg_public_key: String,
    pub joined_at: Option<Timestamp>,
    pub removed_at: Option<Timestamp>,
    #[serde(skip)]
    pub created_by: Option<UserId>,
    /// SHA-256 of the agent credential; never serialized.
    #[serde(skip)]
    pub agent_secret_hash: Option<Vec<u8>>,
    pub created_at: laravel::time::Timestamp,
    pub maintenance_since: Option<Timestamp>,
    pub maintenance_until: Option<Timestamp>,
    pub maintenance_note: Option<String>,
    #[default]
    pub isolated: bool,
}

/// A machine's last heartbeat: one row per machine, written on every heartbeat.
#[model(table = "machine_presence")]
pub(crate) struct MachinePresence {
    #[key]
    pub machine_id: i64,
    pub wg_endpoint: Option<String>,
    pub public_ip: Option<String>,
    #[default]
    pub behind_nat: bool,
    pub last_handshake_at: Option<Timestamp>,
    pub last_seen_at: Option<Timestamp>,
    pub offline_since: Option<Timestamp>,
    pub updated_at: laravel::time::Timestamp,
    #[belongs_to]
    pub machine: BelongsTo<Machine>,
}

/// What a machine's agent last reported about it.
#[model(table = "machine_facts")]
pub(crate) struct MachineFacts {
    #[key]
    pub machine_id: i64,
    pub arch: Option<Arch>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub agent_version: Option<String>,
    pub cpu_cores: Option<i32>,
    pub memory_bytes: Option<i64>,
    pub disk_bytes: Option<i64>,
    pub booted_at: Option<Timestamp>,
    pub terminal_users: Json<Vec<String>>,
    pub reported_at: Timestamp,
}

/// One label on a machine. The table's key is `(machine_id, label)`; `label` stands in for
/// it, so never find, update or delete a `MachineLabel` by key.
#[model(table = "machine_labels")]
pub(crate) struct MachineLabel {
    pub machine_id: i64,
    #[key]
    pub label: String,
}

/// A machine joined with its presence row, read from `machines.*, machine_presence.*` (no
/// column names clash).
pub(crate) struct WithPresence(pub Machine, pub MachinePresence);

impl FromRow for WithPresence {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(Self(Machine::from_row(row)?, MachinePresence::from_row(row)?))
    }
}

/// `machines` joined with `machine_presence`, selecting both rows' columns.
pub(crate) fn with_presence() -> db::Builder {
    db::table(Machine::META.table)
        .join(MachinePresence::META.table, MachinePresence::machine_id.eq(Machine::id))
        .select([db::col("machines.*"), db::col("machine_presence.*")])
}

/// Parse a stored text column into its checked type.
pub(crate) fn parse<T: FromStr<Err: std::fmt::Display>>(column: &str, value: &str) -> Result<T, StoreError> {
    value.parse().map_err(|e| StoreError::Corrupt(format!("{column}: {e}")))
}

impl TryFrom<Machine> for domain::machines::Machine {
    type Error = StoreError;

    fn try_from(m: Machine) -> Result<Self, StoreError> {
        Ok(Self {
            id: MachineId(m.id),
            uuid: m.uuid,
            pool_id: m.pool_id,
            name: parse("name", &m.name)?,
            kind: m.kind,
            status: m.status,
            note: m.note,
            location: m.location,
            mesh_ip: parse("mesh_ip", &m.mesh_ip)?,
            wg_public_key: parse("wg_public_key", &m.wg_public_key)?,
            joined_at: m.joined_at,
            removed_at: m.removed_at,
            created_by: m.created_by,
            created_at: m.created_at.into(),
            maintenance_since: m.maintenance_since,
            maintenance_until: m.maintenance_until,
            maintenance_note: m.maintenance_note,
            isolated: m.isolated,
        })
    }
}

impl TryFrom<MachinePresence> for domain::machines::MachinePresence {
    type Error = StoreError;

    fn try_from(p: MachinePresence) -> Result<Self, StoreError> {
        Ok(Self {
            machine_id: MachineId(p.machine_id),
            wg_endpoint: p.wg_endpoint.as_deref().map(|e| parse("wg_endpoint", e)).transpose()?,
            public_ip: p.public_ip.as_deref().map(|ip| parse("public_ip", ip)).transpose()?,
            behind_nat: p.behind_nat,
            last_handshake_at: p.last_handshake_at,
            last_seen_at: p.last_seen_at,
            offline_since: p.offline_since,
            updated_at: p.updated_at.into(),
        })
    }
}

impl TryFrom<WithPresence> for domain::machines::MachineWithPresence {
    type Error = StoreError;

    fn try_from(WithPresence(machine, presence): WithPresence) -> Result<Self, StoreError> {
        Ok(Self { machine: machine.try_into()?, presence: presence.try_into()? })
    }
}

impl TryFrom<MachineFacts> for domain::machines::MachineFacts {
    type Error = StoreError;

    fn try_from(f: MachineFacts) -> Result<Self, StoreError> {
        Ok(Self {
            machine_id: MachineId(f.machine_id),
            arch: f.arch,
            os: f.os,
            kernel: f.kernel,
            agent_version: f.agent_version.as_deref().map(|v| parse("agent_version", v)).transpose()?,
            cpu_cores: f.cpu_cores,
            memory_bytes: f.memory_bytes.map(Bytes),
            disk_bytes: f.disk_bytes.map(Bytes),
            booted_at: f.booted_at,
            terminal_users: f.terminal_users,
            reported_at: f.reported_at,
        })
    }
}

impl TryFrom<MachineLabel> for (MachineId, domain::types::Label) {
    type Error = StoreError;

    fn try_from(l: MachineLabel) -> Result<Self, StoreError> {
        Ok((MachineId(l.machine_id), parse("label", &l.label)?))
    }
}

/// Every model in `rows` as its domain type.
pub(crate) fn all<M, T: TryFrom<M, Error = StoreError>>(rows: Vec<M>) -> Result<Vec<T>, StoreError> {
    rows.into_iter().map(T::try_from).collect()
}

/// A Laravel unique-constraint failure as [`StoreError::Taken`], as `crate::unique` maps sqlx's.
pub(crate) fn unique(e: laravel::Error, fields: &[(&str, &'static str)]) -> StoreError {
    if let Some(d) =
        e.downcast_ref::<sqlx::Error>().and_then(|e| e.as_database_error()).filter(|d| d.is_unique_violation())
    {
        let msg = format!("{} {}", d.message(), d.constraint().unwrap_or_default());
        if let Some((_, field)) = fields.iter().find(|(column, _)| msg.contains(column)) {
            return StoreError::Taken(field);
        }
    }
    super::db(e)
}

/// End a transaction callback with a store refusal (`PoolFull`, `Taken`, ...): the
/// transaction rolls back, and [`store_error`] gives the refusal back.
pub(crate) fn refuse(e: StoreError) -> laravel::Error {
    laravel::Error::from(e)
}

/// A Laravel error as a store error, keeping a refusal from [`refuse`].
pub(crate) fn store_error(e: laravel::Error) -> StoreError {
    match e.downcast_ref::<StoreError>() {
        Some(StoreError::NotFound) => StoreError::NotFound,
        Some(StoreError::Taken(field)) => StoreError::Taken(field),
        Some(StoreError::InUse(what)) => StoreError::InUse(what),
        Some(StoreError::RangeFull) => StoreError::RangeFull,
        Some(StoreError::PoolFull) => StoreError::PoolFull,
        Some(StoreError::Corrupt(why)) => StoreError::Corrupt(why.clone()),
        _ => super::db(e),
    }
}

/// On SQLite, take the write lock now with a write that changes nothing, so a transaction
/// that must read before it writes still reads what every earlier writer committed (Laravel
/// begins deferred transactions; see `models::write_lock`).
pub(crate) async fn lock_machines() -> laravel::Result<()> {
    db::query!("UPDATE machines SET id = id WHERE id = 0").update().await?;
    Ok(())
}
