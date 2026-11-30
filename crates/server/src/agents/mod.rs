//! The control plane's side of the agents: the join and connect WebSockets, the live
//! connections, and the job that notices machines going quiet.

pub mod connect;
pub mod join;
pub mod watch;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use domain::{
    ids::{MachineId, PoolId},
    store::{MachineStore, PoolStore},
};
use tokio::sync::mpsc;

use crate::{mesh, state::App};

/// Messages queued per connection before the agent counts as too slow and is dropped.
const QUEUE: usize = 16;

/// One live connection, numbered so a stale one can't unregister its replacement.
struct Conn {
    generation: u64,
    tx: mpsc::Sender<proto::ServerMessage>,
}

/// A ping waiting for its result.
pub struct PendingPing {
    /// The run to finish.
    pub run: domain::ids::PingRunId,
    /// The link it measures, for its latency.
    pub pair: Option<domain::mesh::MachinePair>,
}

/// What a terminal's browser socket gets from the agent.
pub enum TerminalEvent {
    /// Output bytes.
    Output(Vec<u8>),
    /// The shell ended.
    Closed(String),
}

/// Every connected agent, by machine, and what is waiting on them. Cheap to clone.
// ponytail: in-process maps, so one server process. A shared bus (Redis, Postgres NOTIFY)
// if intf ever runs several.
#[derive(Clone, Default)]
pub struct Agents {
    conns: Arc<Mutex<HashMap<MachineId, Conn>>>,
    next: Arc<std::sync::atomic::AtomicU64>,
    pings: Arc<Mutex<HashMap<u64, PendingPing>>>,
    terminals: Arc<Mutex<HashMap<uuid::Uuid, mpsc::Sender<TerminalEvent>>>>,
}

impl Agents {
    fn conns(&self) -> std::sync::MutexGuard<'_, HashMap<MachineId, Conn>> {
        self.conns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new connection for `machine`. A previous one is dropped (its queue closes), so
    /// one machine never has two.
    pub fn register(&self, machine: MachineId) -> (u64, mpsc::Receiver<proto::ServerMessage>) {
        let generation = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(QUEUE);
        self.conns().insert(machine, Conn { generation, tx });
        (generation, rx)
    }

    /// Forget `machine`'s connection, if it's still this one.
    pub fn unregister(&self, machine: MachineId, generation: u64) {
        let mut conns = self.conns();
        if conns.get(&machine).is_some_and(|c| c.generation == generation) {
            conns.remove(&machine);
        }
    }

    /// Whether `machine` is connected.
    pub fn is_connected(&self, machine: MachineId) -> bool {
        self.conns().contains_key(&machine)
    }

    /// Queue a message for `machine`, if connected. A full queue drops the connection:
    /// the agent gets the whole config again when it reconnects.
    pub fn send(&self, machine: MachineId, msg: proto::ServerMessage) {
        tracing::debug!(machine = machine.0, kind = msg.kind(), "to agent");
        let mut conns = self.conns();
        if let Some(conn) = conns.get(&machine)
            && conn.tx.try_send(msg).is_err()
        {
            tracing::warn!(machine = machine.0, "agent too slow; dropping its connection");
            conns.remove(&machine);
        }
    }

    /// Remember a ping sent to an agent; returns the id to send with it.
    pub fn expect_ping(&self, pending: PendingPing) -> u64 {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.pings.lock().unwrap_or_else(PoisonError::into_inner).insert(id, pending);
        id
    }

    /// The ping `id` answers, if one is waiting.
    pub fn take_ping(&self, id: u64) -> Option<PendingPing> {
        self.pings.lock().unwrap_or_else(PoisonError::into_inner).remove(&id)
    }

    /// Route a terminal's output to `tx` (its browser socket).
    pub fn attach_terminal(&self, session: uuid::Uuid, tx: mpsc::Sender<TerminalEvent>) {
        self.terminals.lock().unwrap_or_else(PoisonError::into_inner).insert(session, tx);
    }

    /// Stop routing a terminal.
    pub fn detach_terminal(&self, session: uuid::Uuid) {
        self.terminals.lock().unwrap_or_else(PoisonError::into_inner).remove(&session);
    }

    /// Hand an agent's terminal event to the browser socket, if one is attached.
    pub fn terminal_event(&self, session: uuid::Uuid, event: TerminalEvent) {
        let tx = self.terminals.lock().unwrap_or_else(PoisonError::into_inner).get(&session).cloned();
        if let Some(tx) = tx
            && tx.try_send(event).is_err()
        {
            tracing::warn!(%session, "terminal browser too slow; output dropped");
        }
    }

    /// Tell `machine` to stop and not come back (removed, credential replaced).
    pub fn goodbye(&self, machine: MachineId, reason: &str) {
        self.send(machine, proto::ServerMessage::Goodbye { reason: reason.to_owned() });
        self.conns().remove(&machine);
    }
}

/// Send every connected machine of `pool` its current config. Run after anything that
/// changes the mesh: a join, a hub change, a removal, a hub's address changing.
pub async fn push_pool(app: &App, pool: PoolId) {
    let result = async {
        let Some(pool) = app.store.pool_by_id(pool).await? else { return Ok(()) };
        let machines = app.store.machines(pool.id).await?;
        for m in &machines {
            if app.agents.is_connected(m.machine.id) {
                let config = mesh::config_for(&pool, &m.machine, &machines);
                app.agents.send(m.machine.id, proto::ServerMessage::Config(config));
            }
        }
        Ok::<_, domain::store::StoreError>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, pool = pool.0, "pushing configs");
    }
}
