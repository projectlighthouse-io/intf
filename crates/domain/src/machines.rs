//! Machines in a pool, their live presence and the facts their agent reports.

use serde::{Deserialize, Serialize};

use crate::{
    ids::{MachineId, MachineUuid, PoolId, UserId},
    time::Timestamp,
    types::{AgentVersion, Bytes, Endpoint, IpAddress, Label, MachineName, WgPublicKey},
};

/// What kind of computer it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "models.ts")]
pub enum MachineKind {
    /// Any Linux box.
    Linux,
    /// A Mac; runs workloads in a small Linux VM.
    Mac,
    /// A Raspberry Pi.
    RaspberryPi,
}

/// Where a machine is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "models.ts")]
pub enum MachineStatus {
    /// Token used, waiting for the first handshake.
    Joining,
    /// Handshaking with the mesh.
    Online,
    /// No handshake for longer than the offline threshold.
    Offline,
    /// Joining failed; see its join attempt.
    JoinFailed,
    /// Removed from the pool.
    Removed,
}

/// CPU architecture the agent reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    /// 64-bit Intel/AMD.
    X86_64,
    /// 64-bit ARM.
    Aarch64,
    /// 32-bit ARM.
    Armv7,
}

/// A machine: identity and settings. Changes rarely.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Machine {
    /// Internal id.
    pub id: MachineId,
    /// Public id.
    pub uuid: MachineUuid,
    /// The one pool it is in.
    pub pool_id: PoolId,
    /// Also its hostname on the mesh.
    pub name: MachineName,
    /// What kind of computer.
    pub kind: MachineKind,
    /// Lifecycle state.
    pub status: MachineStatus,
    /// Free text.
    pub note: Option<String>,
    /// Set by the user, e.g. "lon1" or "home".
    pub location: Option<String>,
    /// Its address on the mesh, from the pool's range.
    pub mesh_ip: IpAddress,
    /// The private key never leaves the machine.
    pub wg_public_key: WgPublicKey,
    /// First handshake.
    pub joined_at: Option<Timestamp>,
    /// Removed from the pool.
    pub removed_at: Option<Timestamp>,
    /// Who added it, when a person did.
    pub created_by: Option<UserId>,
    /// Created.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
    /// In maintenance since; `None` when not in maintenance.
    pub maintenance_since: Option<Timestamp>,
    /// When maintenance ends by itself; `None`: until it's turned off.
    pub maintenance_until: Option<Timestamp>,
    /// Why, e.g. "disk swap".
    pub maintenance_note: Option<String>,
    /// While in maintenance, only its link to the hub carries traffic.
    pub isolated: bool,
}

impl Machine {
    /// Whether it's in maintenance at `now`.
    pub fn in_maintenance(&self, now: Timestamp) -> bool {
        self.maintenance_since.is_some() && self.maintenance_until.is_none_or(|u| u.0 > now.0)
    }

    /// Whether only its hub link carries traffic at `now`.
    pub fn is_isolated(&self, now: Timestamp) -> bool {
        self.isolated && self.in_maintenance(now)
    }
}

/// Maintenance to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maintenance {
    /// Ends by itself then; `None`: until turned off.
    pub until: Option<Timestamp>,
    /// Why.
    pub note: Option<String>,
    /// Keep only the hub link.
    pub isolated: bool,
}

/// Written on every heartbeat; its own narrow row so those writes don't touch `machines`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MachinePresence {
    /// The machine.
    pub machine_id: MachineId,
    /// Last seen `ip:port`.
    pub wg_endpoint: Option<Endpoint>,
    /// `None` when behind NAT. Needed to be a hub.
    pub public_ip: Option<IpAddress>,
    /// No public IP reachable from outside.
    pub behind_nat: bool,
    /// Last WireGuard handshake with the hub.
    pub last_handshake_at: Option<Timestamp>,
    /// Last heartbeat from the agent.
    pub last_seen_at: Option<Timestamp>,
    /// The last heartbeat before it last went offline.
    pub offline_since: Option<Timestamp>,
    /// Row written.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub updated_at: Timestamp,
}

/// A heartbeat's worth of presence. Each write replaces all of these fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceUpdate {
    /// Last seen `ip:port`.
    pub wg_endpoint: Option<Endpoint>,
    /// `None` when behind NAT.
    pub public_ip: Option<IpAddress>,
    /// No public IP reachable from outside.
    pub behind_nat: bool,
    /// Last WireGuard handshake with the hub.
    pub last_handshake_at: Option<Timestamp>,
}

/// A machine with its presence, for lists and the network map.
#[derive(Debug, Clone)]
pub struct MachineWithPresence {
    /// Identity and settings.
    pub machine: Machine,
    /// Live state.
    pub presence: MachinePresence,
}

/// Reported by the agent at connect and when they change.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MachineFacts {
    /// The machine.
    pub machine_id: MachineId,
    /// CPU architecture.
    pub arch: Option<Arch>,
    /// Display text, e.g. "Debian 12".
    pub os: Option<String>,
    /// Kernel release.
    pub kernel: Option<String>,
    /// intf agent version.
    pub agent_version: Option<AgentVersion>,
    /// Logical CPUs.
    pub cpu_cores: Option<i32>,
    /// Total memory.
    pub memory_bytes: Option<Bytes>,
    /// Total disk.
    pub disk_bytes: Option<Bytes>,
    /// When it last booted.
    pub booted_at: Option<Timestamp>,
    /// Unix users the agent allows terminals for. Empty: terminals are off.
    pub terminal_users: sqlx::types::Json<Vec<String>>,
    /// When the agent sent these.
    pub reported_at: Timestamp,
}

/// What a person can change about a machine.
#[derive(Debug, Clone)]
pub struct MachineEdit {
    /// Also its hostname.
    pub name: MachineName,
    /// Free text.
    pub note: Option<String>,
    /// e.g. "lon1".
    pub location: Option<String>,
    /// Replaces all its labels.
    pub labels: Vec<Label>,
}

/// What it takes to add a machine. The store allocates `mesh_ip`.
#[derive(Debug, Clone)]
pub struct NewMachine {
    /// Pool to join.
    pub pool_id: PoolId,
    /// Unique among the pool's machines.
    pub name: MachineName,
    /// What kind of computer.
    pub kind: MachineKind,
    /// Made on the machine; the private key stays there.
    pub wg_public_key: WgPublicKey,
    /// Who added it, when a person did.
    pub created_by: Option<UserId>,
    /// Labels to start with (e.g. from the join token).
    pub labels: Vec<Label>,
}
