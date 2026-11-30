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

/// Every connected agent, by machine. Cheap to clone.
// ponytail: in-process map, so one server process. A shared bus (Redis, Postgres NOTIFY)
// if intf ever runs several.
#[derive(Clone, Default)]
pub struct Agents {
    conns: Arc<Mutex<HashMap<MachineId, Conn>>>,
    next: Arc<std::sync::atomic::AtomicU64>,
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
        let mut conns = self.conns();
        if let Some(conn) = conns.get(&machine)
            && conn.tx.try_send(msg).is_err()
        {
            tracing::warn!(machine = machine.0, "agent too slow; dropping its connection");
            conns.remove(&machine);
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
