//! `agent_connections`, `mesh_links`, `ping_runs` and `terminal_sessions`: what runs between
//! machines, and between a machine and the server.

use domain::{
    ids::{
        AgentConnectionId, MachineId, MeshLinkId, PingRunId, PingRunUuid, PoolId, TerminalSessionId,
        TerminalSessionUuid, UserId,
    },
    mesh::{DisconnectReason, LinkPath, TerminalEndReason},
    store::StoreError,
    time::Timestamp,
    types::{Bytes, Millis},
};
use laravel::{
    db::Json,
    model::{BelongsTo, model},
};

use super::machines::{Machine, parse};

/// One agent's WebSocket connection, from connect to disconnect.
#[model(table = "agent_connections")]
pub(crate) struct AgentConnection {
    pub id: i64,
    pub machine_id: i64,
    pub agent_version: Option<String>,
    pub remote_addr: Option<String>,
    pub connected_at: Timestamp,
    pub disconnected_at: Option<Timestamp>,
    pub disconnect_reason: Option<DisconnectReason>,
    #[belongs_to]
    pub machine: BelongsTo<Machine>,
}

/// The link between two machines of a pool: one row per pair, smaller machine id first.
#[model(table = "mesh_links")]
pub(crate) struct MeshLink {
    pub id: i64,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub machine_a_id: i64,
    pub machine_b_id: i64,
    pub path: LinkPath,
    pub last_handshake_at: Option<Timestamp>,
    pub latency_ms: Option<f64>,
    #[default]
    pub rx_bytes: i64,
    #[default]
    pub tx_bytes: i64,
    pub updated_at: laravel::time::Timestamp,
    #[belongs_to(foreign_key = "machine_a_id")]
    pub machine_a: BelongsTo<Machine>,
    #[belongs_to(foreign_key = "machine_b_id")]
    pub machine_b: BelongsTo<Machine>,
}

/// A ping from one machine (or the server) to another.
#[model(table = "ping_runs")]
pub(crate) struct PingRun {
    pub id: i64,
    pub uuid: PingRunUuid,
    pub from_machine_id: Option<i64>,
    pub to_machine_id: i64,
    #[serde(skip)]
    pub requested_by: UserId,
    pub sent: i64,
    pub received: i64,
    pub avg_ms: Option<f64>,
    pub replies: Option<Json<Vec<Option<f64>>>>,
    pub created_at: laravel::time::Timestamp,
}

/// A browser terminal on a machine.
#[model(table = "terminal_sessions")]
pub(crate) struct TerminalSession {
    pub id: i64,
    pub uuid: TerminalSessionUuid,
    pub machine_id: i64,
    #[serde(skip)]
    pub user_id: UserId,
    pub unix_user: String,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub end_reason: Option<TerminalEndReason>,
}

impl TryFrom<AgentConnection> for domain::mesh::AgentConnection {
    type Error = StoreError;

    fn try_from(c: AgentConnection) -> Result<Self, StoreError> {
        Ok(Self {
            id: AgentConnectionId(c.id),
            machine_id: MachineId(c.machine_id),
            agent_version: c.agent_version.as_deref().map(|v| parse("agent_version", v)).transpose()?,
            remote_addr: c.remote_addr.as_deref().map(|a| parse("remote_addr", a)).transpose()?,
            connected_at: c.connected_at,
            disconnected_at: c.disconnected_at,
            disconnect_reason: c.disconnect_reason,
        })
    }
}

impl From<MeshLink> for domain::mesh::MeshLink {
    fn from(l: MeshLink) -> Self {
        Self {
            id: MeshLinkId(l.id),
            pool_id: l.pool_id,
            machine_a_id: MachineId(l.machine_a_id),
            machine_b_id: MachineId(l.machine_b_id),
            path: l.path,
            last_handshake_at: l.last_handshake_at,
            latency_ms: l.latency_ms.map(Millis),
            rx_bytes: Bytes(l.rx_bytes),
            tx_bytes: Bytes(l.tx_bytes),
            updated_at: l.updated_at.into(),
        }
    }
}

impl From<PingRun> for domain::mesh::PingRun {
    fn from(p: PingRun) -> Self {
        Self {
            id: PingRunId(p.id),
            uuid: p.uuid,
            from_machine_id: p.from_machine_id.map(MachineId),
            to_machine_id: MachineId(p.to_machine_id),
            requested_by: p.requested_by,
            sent: p.sent,
            received: p.received,
            avg_ms: p.avg_ms.map(Millis),
            replies: p.replies,
            created_at: p.created_at.into(),
        }
    }
}

impl From<TerminalSession> for domain::mesh::TerminalSession {
    fn from(t: TerminalSession) -> Self {
        Self {
            id: TerminalSessionId(t.id),
            uuid: t.uuid,
            machine_id: MachineId(t.machine_id),
            user_id: t.user_id,
            unix_user: t.unix_user,
            started_at: t.started_at,
            ended_at: t.ended_at,
            end_reason: t.end_reason,
        }
    }
}
