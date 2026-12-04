use domain::{
    ids::{AgentConnectionId, MachineId},
    mesh::DisconnectReason,
    store::{AgentConnectionStore, StoreResult},
    time::Timestamp,
    types::{AgentVersion, IpAddress},
};

use crate::{
    SqliteStore,
    models::{self, mesh::AgentConnection},
    one_row,
};

impl AgentConnectionStore for SqliteStore {
    async fn open_connection(
        &self,
        machine: MachineId,
        agent_version: Option<AgentVersion>,
        remote_addr: Option<IpAddress>,
        now: Timestamp,
    ) -> StoreResult<AgentConnectionId> {
        self.in_app(async move {
            let connection = AgentConnection::create()
                .machine_id(machine.0)
                .agent_version(agent_version.map(|v| v.to_string()))
                .remote_addr(remote_addr.map(|a| a.to_string()))
                .connected_at(now)
                .await
                .map_err(models::db)?;
            Ok(AgentConnectionId(connection.id))
        })
        .await
    }

    async fn close_connection(
        &self,
        connection: AgentConnectionId,
        reason: DisconnectReason,
        now: Timestamp,
    ) -> StoreResult<()> {
        self.in_app(async move {
            let done = AgentConnection::query()
                .filter(AgentConnection::id.eq(connection.0) & AgentConnection::disconnected_at.is_null())
                .update()
                .disconnected_at(Some(now))
                .disconnect_reason(Some(reason))
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn is_connected(&self, machine: MachineId) -> StoreResult<bool> {
        self.in_app(async move {
            AgentConnection::query()
                .filter(AgentConnection::machine_id.eq(machine.0) & AgentConnection::disconnected_at.is_null())
                .exists()
                .await
                .map_err(models::db)
        })
        .await
    }

    async fn close_all_connections(&self, now: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            AgentConnection::query()
                .filter(AgentConnection::disconnected_at.is_null())
                .update()
                .disconnected_at(Some(now))
                .disconnect_reason(Some(DisconnectReason::ServerRestart))
                .await
                .map_err(models::db)
        })
        .await
    }
}
