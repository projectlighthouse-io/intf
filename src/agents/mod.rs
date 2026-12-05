//! The control plane's side of the agents: the join and connect WebSockets, the live
//! connections, and the job that notices machines going quiet.

pub mod connect;
pub mod join;
pub mod logs;
pub mod watch;

use domain::{
    ids::{AgentConnectionId, MachineId, PoolId},
    store::{AgentConnectionStore, MachineStore, PoolStore},
};

use crate::{
    bus::{Bus, BusError, LocalBus, Message, Subscription, Topic},
    mesh,
    state::App,
};

/// Read an agent's message. Laravel for Rust turns on serde_json's `arbitrary_precision` for
/// the whole binary, and with it `from_str` can't read a float inside a tagged enum (heartbeat
/// metrics, ping times: "invalid type: map, expected f64"). Going through `Value` reads them.
pub(crate) fn parse<T: serde::de::DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_value(serde_json::from_str(text)?)
}

/// Reaching agents and terminals through the [`Bus`], wherever their sockets are. Cheap
/// to clone.
#[derive(Clone)]
pub struct Agents {
    bus: LocalBus,
    store: store::SqlStore,
}

impl Agents {
    /// Agents reached over `bus`; who is connected comes from `store`.
    pub fn new(bus: LocalBus, store: store::SqlStore) -> Self {
        Self { bus, store }
    }

    /// What `machine`'s connection `connection` must send its agent. Any older connection
    /// from the same machine is told to close, so one machine never has two.
    pub async fn listen(&self, machine: MachineId, connection: AgentConnectionId) -> Result<Subscription, BusError> {
        let sub = self.bus.subscribe(Topic::Agent(machine.0)).await?;
        self.bus.publish(Topic::Agent(machine.0), Message::Replaced { connection: connection.0 }).await?;
        Ok(sub)
    }

    /// Whether `machine` has a connection open. A store error counts as not connected.
    pub async fn is_connected(&self, machine: MachineId) -> bool {
        self.store.is_connected(machine).await.unwrap_or_else(|e| {
            tracing::error!(error = %e, machine = machine.0, "agent connected?");
            false
        })
    }

    /// Send `msg` to `machine`'s agent, if connected. An agent too slow to keep up is
    /// dropped and gets the whole config again when it reconnects.
    pub async fn send(&self, machine: MachineId, msg: proto::ServerMessage) {
        tracing::debug!(machine = machine.0, kind = msg.kind(), "to agent");
        self.publish(Topic::Agent(machine.0), Message::ToAgent(msg)).await;
    }

    /// Tell `machine` to stop and not come back (removed, credential replaced).
    pub async fn goodbye(&self, machine: MachineId, reason: &str) {
        self.send(machine, proto::ServerMessage::Goodbye { reason: reason.to_owned() }).await;
    }

    /// What the agent sends a terminal's browser socket.
    pub async fn terminal_events(&self, session: uuid::Uuid) -> Result<Subscription, BusError> {
        self.bus.subscribe(Topic::Terminal(session)).await
    }

    /// Hand an agent's terminal output or end to the browser socket, if one is listening.
    pub async fn terminal_event(&self, session: uuid::Uuid, event: Message) {
        self.publish(Topic::Terminal(session), event).await;
    }

    async fn publish(&self, topic: Topic, msg: Message) {
        if let Err(e) = self.bus.publish(topic, msg).await {
            tracing::error!(error = %e, ?topic, "bus");
        }
    }
}

/// Send every connected machine of `pool` its current config. Run after anything that
/// changes the mesh: a join, a hub change, a removal, a hub's address changing.
pub async fn push_pool(app: &App, pool: PoolId) {
    let result = async {
        let Some(pool) = app.store.pool_by_id(pool).await? else { return Ok(()) };
        let machines = app.store.machines(pool.id).await?;
        let access = mesh::Access::load(&app.store, pool.id).await?;
        for m in &machines {
            if app.agents.is_connected(m.machine.id).await {
                let config = mesh::config_for(&pool, &m.machine, &machines, &access);
                app.agents.send(m.machine.id, proto::ServerMessage::Config(config)).await;
            }
        }
        Ok::<_, domain::store::StoreError>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, pool = pool.0, "pushing configs");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn floats_in_agent_messages_parse() {
        let beat = r#"{"type":"heartbeat","peers":[],"addresses":[],"metrics":{"cpu_pct":12.5,"load_1m":1e-7,"mem_used_bytes":100,"disk_used_bytes":5,"temp_c":null}}"#;
        assert!(
            matches!(super::parse::<proto::AgentMessage>(beat), Ok(proto::AgentMessage::Heartbeat { metrics: Some(m), .. }) if m.cpu_pct == Some(12.5))
        );
    }
}
