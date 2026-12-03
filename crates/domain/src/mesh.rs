//! Links between machines, health samples, agent connections, pings and terminals.
//! Types only for now; their stores arrive with the floors that use them (4 and 5).

use serde::{Deserialize, Serialize};

use crate::{
    ids::{
        AgentConnectionId, MachineId, MeshLinkId, PingRunId, PingRunUuid, PoolId, TerminalSessionId,
        TerminalSessionUuid, UserId,
    },
    time::Timestamp,
    types::{AgentVersion, Bytes, IpAddress, Millis},
};

/// How two machines reach each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "models.ts")]
pub enum LinkPath {
    /// Through the hub. The default for two machines behind NAT.
    ViaHub,
    /// Straight between the two.
    Direct,
    /// Through a relay over HTTPS (later).
    Relayed,
}

/// A link between two machines. One row per pair, smaller id first.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MeshLink {
    /// Internal id.
    pub id: MeshLinkId,
    /// Pool both machines are in.
    pub pool_id: PoolId,
    /// The smaller machine id.
    pub machine_a_id: MachineId,
    /// The larger machine id.
    pub machine_b_id: MachineId,
    /// How they reach each other.
    pub path: LinkPath,
    /// Last handshake between them.
    pub last_handshake_at: Option<Timestamp>,
    /// Round trip.
    pub latency_ms: Option<Millis>,
    /// Received over the link.
    pub rx_bytes: Bytes,
    /// Sent over the link.
    pub tx_bytes: Bytes,
    /// Row written.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub updated_at: Timestamp,
}

/// Two different machines, ordered. The only way to build a link key, so `(pi, mac)` and
/// `(mac, pi)` are the same pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MachinePair {
    a: MachineId,
    b: MachineId,
}

impl MachinePair {
    /// `None` when both are the same machine.
    pub fn new(x: MachineId, y: MachineId) -> Option<Self> {
        match x.cmp(&y) {
            std::cmp::Ordering::Less => Some(Self { a: x, b: y }),
            std::cmp::Ordering::Greater => Some(Self { a: y, b: x }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// The smaller id.
    pub fn a(self) -> MachineId {
        self.a
    }

    /// The larger id.
    pub fn b(self) -> MachineId {
        self.b
    }
}

/// One health sample. Kept for a retention period, then deleted.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MachineMetric {
    /// The machine.
    pub machine_id: MachineId,
    /// When sampled.
    pub recorded_at: Timestamp,
    /// CPU busy, 0-100.
    pub cpu_pct: Option<f64>,
    /// One-minute load average.
    pub load_1m: Option<f64>,
    /// Memory in use.
    pub mem_used_bytes: Option<Bytes>,
    /// Disk in use.
    pub disk_used_bytes: Option<Bytes>,
    /// CPU temperature.
    pub temp_c: Option<f64>,
    /// Swap in use.
    pub swap_used_bytes: Option<Bytes>,
    /// Bytes received since the previous sample.
    pub net_rx_bytes: Option<Bytes>,
    /// Bytes sent since the previous sample.
    pub net_tx_bytes: Option<Bytes>,
}

/// How much time one rollup covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum RollupSize {
    /// One minute, from raw samples.
    Minute,
    /// One hour, from minute rollups.
    Hour,
}

impl RollupSize {
    /// Its length in seconds.
    pub fn secs(self) -> i64 {
        match self {
            Self::Minute => 60,
            Self::Hour => 3600,
        }
    }
}

/// A machine's samples summed up over a minute or an hour.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MetricRollup {
    /// Start of the bucket.
    pub bucket_at: Timestamp,
    /// Mean CPU busy.
    pub cpu_avg: Option<f64>,
    /// Highest CPU busy.
    pub cpu_max: Option<f64>,
    /// Mean memory in use.
    pub mem_used_avg: Option<Bytes>,
    /// Most disk in use.
    pub disk_used_max: Option<Bytes>,
    /// Bytes received during the bucket.
    pub net_rx_bytes: Option<Bytes>,
    /// Bytes sent during the bucket.
    pub net_tx_bytes: Option<Bytes>,
}

/// Why an agent's connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum DisconnectReason {
    /// The agent shut down cleanly.
    AgentStopped,
    /// The connection dropped.
    NetworkLost,
    /// The control plane restarted.
    ServerRestart,
    /// A newer connection from the same machine took over.
    Replaced,
    /// The machine was removed.
    Removed,
}

/// One long-lived agent connection.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AgentConnection {
    /// Internal id.
    pub id: AgentConnectionId,
    /// The machine.
    pub machine_id: MachineId,
    /// Version it reported.
    pub agent_version: Option<AgentVersion>,
    /// Where it connected from.
    pub remote_addr: Option<IpAddress>,
    /// Opened.
    pub connected_at: Timestamp,
    /// Closed.
    pub disconnected_at: Option<Timestamp>,
    /// Why it closed.
    pub disconnect_reason: Option<DisconnectReason>,
}

/// A ping someone ran from the UI.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PingRun {
    /// Internal id.
    pub id: PingRunId,
    /// Public id.
    pub uuid: PingRunUuid,
    /// `None` = sent from the control plane.
    pub from_machine_id: Option<MachineId>,
    /// Target.
    pub to_machine_id: MachineId,
    /// Who ran it.
    pub requested_by: UserId,
    /// Packets sent.
    pub sent: i64,
    /// Replies received.
    pub received: i64,
    /// Mean round trip of the replies.
    pub avg_ms: Option<Millis>,
    /// Per packet: round trip in ms, `None` if lost. `None` overall while running.
    pub replies: Option<sqlx::types::Json<Vec<Option<f64>>>>,
    /// Run.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

/// Why a terminal session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TerminalEndReason {
    /// The user closed it.
    Closed,
    /// Nothing typed for too long.
    IdleTimeout,
    /// The browser went away.
    Disconnected,
    /// The machine went offline.
    MachineOffline,
}

/// A terminal opened on a machine.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TerminalSession {
    /// Internal id.
    pub id: TerminalSessionId,
    /// Public id.
    pub uuid: TerminalSessionUuid,
    /// Where.
    pub machine_id: MachineId,
    /// Who.
    pub user_id: UserId,
    /// Unix account it runs as, e.g. `sam`.
    pub unix_user: String,
    /// Opened.
    pub started_at: Timestamp,
    /// Closed.
    pub ended_at: Option<Timestamp>,
    /// Why it closed.
    pub end_reason: Option<TerminalEndReason>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_is_ordered_and_rejects_self() {
        let p = MachinePair::new(MachineId(9), MachineId(3)).expect("pair");
        assert_eq!((p.a(), p.b()), (MachineId(3), MachineId(9)));
        assert_eq!(MachinePair::new(MachineId(3), MachineId(9)), Some(p));
        assert_eq!(MachinePair::new(MachineId(3), MachineId(3)), None);
    }
}
