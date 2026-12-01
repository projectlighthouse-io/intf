use domain::{
    ids::{AgentConnectionId, MachineId},
    mesh::DisconnectReason,
    store::{AgentConnectionStore, StoreResult},
    time::Timestamp,
    types::{AgentVersion, IpAddress},
};

use crate::{SqliteStore, db, one_row};

impl AgentConnectionStore for SqliteStore {
    async fn open_connection(
        &self,
        machine: MachineId,
        agent_version: Option<AgentVersion>,
        remote_addr: Option<IpAddress>,
        now: Timestamp,
    ) -> StoreResult<AgentConnectionId> {
        run!(&self.pool, |p| {
            sqlx::query_scalar(
                "INSERT INTO agent_connections (machine_id, agent_version, remote_addr, connected_at) \
             VALUES ($1, $2, $3, $4) \
             RETURNING id",
            )
            .bind(machine)
            .bind(agent_version)
            .bind(remote_addr)
            .bind(now)
            .fetch_one(p)
            .await
            .map(AgentConnectionId)
            .map_err(db)
        })
    }

    async fn close_connection(
        &self,
        connection: AgentConnectionId,
        reason: DisconnectReason,
        now: Timestamp,
    ) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE agent_connections \
             SET disconnected_at = $1, disconnect_reason = $2 \
             WHERE id = $3 AND disconnected_at IS NULL",
            )
            .bind(now)
            .bind(reason)
            .bind(connection)
            .execute(p)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn is_connected(&self, machine: MachineId) -> StoreResult<bool> {
        run!(&self.pool, |p| {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) \
             FROM agent_connections \
             WHERE machine_id = $1 AND disconnected_at IS NULL",
            )
            .bind(machine)
            .fetch_one(p)
            .await
            .map(|n| n > 0)
            .map_err(db)
        })
    }

    async fn close_all_connections(&self, now: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE agent_connections \
             SET disconnected_at = $1, disconnect_reason = 'server_restart' \
             WHERE disconnected_at IS NULL",
            )
            .bind(now)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected())
        })
    }
}
