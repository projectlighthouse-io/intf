use domain::{
    ids::{MachineId, PingRunId, PingRunUuid, PoolId, TerminalSessionId, TerminalSessionUuid, UserId},
    mesh::{LinkPath, MachineMetric, MachinePair, MeshLink, PingRun, TerminalEndReason, TerminalSession},
    store::{MeshLinkStore, MetricsStore, PingStore, StoreResult, TerminalStore},
    time::Timestamp,
    types::{Bytes, Millis},
};
use sqlx::types::Json;

use crate::{SqliteStore, db, one_row};

/// Every column `MeshLink` reads.
const LINK: &str =
    "id, pool_id, machine_a_id, machine_b_id, path, last_handshake_at, latency_ms, rx_bytes, tx_bytes, updated_at";

/// Every column `MachineMetric` reads.
const METRIC: &str =
    "machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c, swap_used_bytes";

/// Every column `PingRun` reads.
const PING: &str =
    "id, uuid, from_machine_id, to_machine_id, requested_by, sent, received, avg_ms, replies, created_at";

/// Every column `TerminalSession` reads.
const TERMINAL: &str = "id, uuid, machine_id, user_id, unix_user, started_at, ended_at, end_reason";

impl MeshLinkStore for SqliteStore {
    async fn upsert_link(
        &self,
        pool: PoolId,
        pair: MachinePair,
        path: LinkPath,
        last_handshake_at: Option<Timestamp>,
        rx: Bytes,
        tx: Bytes,
        now: Timestamp,
    ) -> StoreResult<()> {
        sqlx::query(
            "insert into mesh_links (pool_id, machine_a_id, machine_b_id, path, last_handshake_at, rx_bytes, tx_bytes, updated_at) \
             values (?, ?, ?, ?, ?, ?, ?, ?) \
             on conflict (machine_a_id, machine_b_id) do update set \
                path = excluded.path, last_handshake_at = excluded.last_handshake_at, \
                rx_bytes = excluded.rx_bytes, tx_bytes = excluded.tx_bytes, updated_at = excluded.updated_at",
        )
        .bind(pool)
        .bind(pair.a())
        .bind(pair.b())
        .bind(path)
        .bind(last_handshake_at)
        .bind(rx)
        .bind(tx)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    async fn set_latency(&self, pair: MachinePair, ms: Millis) -> StoreResult<()> {
        sqlx::query("update mesh_links set latency_ms = ? where machine_a_id = ? and machine_b_id = ?")
            .bind(ms)
            .bind(pair.a())
            .bind(pair.b())
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn links(&self, pool: PoolId) -> StoreResult<Vec<MeshLink>> {
        // A removed machine's links go with it.
        sqlx::query_as(&format!(
            "SELECT {LINK} FROM mesh_links \
             WHERE pool_id = ? \
               AND machine_a_id IN (SELECT id FROM machines WHERE removed_at IS NULL) \
               AND machine_b_id IN (SELECT id FROM machines WHERE removed_at IS NULL) \
             ORDER BY machine_a_id, machine_b_id"
        ))
        .bind(pool)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }
}

impl MetricsStore for SqliteStore {
    async fn record_metric(&self, m: MachineMetric) -> StoreResult<()> {
        sqlx::query(&format!("INSERT OR IGNORE INTO machine_metrics ({METRIC}) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"))
            .bind(m.machine_id)
            .bind(m.recorded_at)
            .bind(m.cpu_pct)
            .bind(m.load_1m)
            .bind(m.mem_used_bytes)
            .bind(m.disk_used_bytes)
            .bind(m.temp_c)
            .bind(m.swap_used_bytes)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn metrics(&self, machine: MachineId, since: Timestamp) -> StoreResult<Vec<MachineMetric>> {
        sqlx::query_as(&format!(
            "select {METRIC} from machine_metrics where machine_id = ? and recorded_at >= ? order by recorded_at"
        ))
        .bind(machine)
        .bind(since)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn prune_metrics(&self, before: Timestamp) -> StoreResult<u64> {
        let done = sqlx::query("delete from machine_metrics where recorded_at < ?")
            .bind(before)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(done.rows_affected())
    }
}

impl PingStore for SqliteStore {
    async fn start_ping(
        &self,
        from: Option<MachineId>,
        to: MachineId,
        by: UserId,
        count: u8,
        now: Timestamp,
    ) -> StoreResult<PingRun> {
        sqlx::query_as(&format!(
            "insert into ping_runs (uuid, from_machine_id, to_machine_id, requested_by, sent, received, created_at) \
             values (?, ?, ?, ?, ?, 0, ?) returning {PING}"
        ))
        .bind(PingRunUuid::new())
        .bind(from)
        .bind(to)
        .bind(by)
        .bind(i64::from(count))
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db)
    }

    async fn finish_ping(&self, run: PingRunId, replies: &[Option<f64>]) -> StoreResult<()> {
        let got: Vec<f64> = replies.iter().flatten().copied().collect();
        #[allow(clippy::cast_precision_loss)] // at most 10 packets
        let avg = (!got.is_empty()).then(|| got.iter().sum::<f64>() / got.len() as f64);
        let done = sqlx::query(
            "update ping_runs set sent = ?, received = ?, avg_ms = ?, replies = ? where id = ? and replies is null",
        )
        .bind(i64::try_from(replies.len()).unwrap_or(i64::MAX))
        .bind(i64::try_from(got.len()).unwrap_or(i64::MAX))
        .bind(avg)
        .bind(Json(replies))
        .bind(run)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        one_row(done.rows_affected())
    }

    async fn latest_ping(&self, to: MachineId) -> StoreResult<Option<PingRun>> {
        sqlx::query_as(&format!("select {PING} from ping_runs where to_machine_id = ? order by id desc limit 1"))
            .bind(to)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }
}

impl TerminalStore for SqliteStore {
    async fn open_terminal(
        &self,
        machine: MachineId,
        user: UserId,
        unix_user: &str,
        now: Timestamp,
    ) -> StoreResult<TerminalSession> {
        sqlx::query_as(&format!(
            "insert into terminal_sessions (uuid, machine_id, user_id, unix_user, started_at) values (?, ?, ?, ?, ?) returning {TERMINAL}"
        ))
        .bind(TerminalSessionUuid::new())
        .bind(machine)
        .bind(user)
        .bind(unix_user)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db)
    }

    async fn close_terminal(
        &self,
        session: TerminalSessionId,
        reason: TerminalEndReason,
        now: Timestamp,
    ) -> StoreResult<bool> {
        let done =
            sqlx::query("UPDATE terminal_sessions SET ended_at = ?, end_reason = ? WHERE id = ? AND ended_at IS NULL")
                .bind(now)
                .bind(reason)
                .bind(session)
                .execute(&self.pool)
                .await
                .map_err(db)?;
        Ok(done.rows_affected() == 1)
    }

    async fn terminal(&self, uuid: TerminalSessionUuid) -> StoreResult<Option<TerminalSession>> {
        sqlx::query_as(&format!("select {TERMINAL} from terminal_sessions where uuid = ?"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)
    }

    async fn open_terminals(&self, user: UserId) -> StoreResult<Vec<TerminalSession>> {
        sqlx::query_as(&format!(
            "select {TERMINAL} from terminal_sessions where user_id = ? and ended_at is null order by id desc"
        ))
        .bind(user)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn close_all_terminals(&self, now: Timestamp) -> StoreResult<u64> {
        let done = sqlx::query(
            "update terminal_sessions set ended_at = ?, end_reason = 'disconnected' where ended_at is null",
        )
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(done.rows_affected())
    }
}
