use domain::{
    ids::{MachineId, PingRunId, PingRunUuid, PoolId, TerminalSessionId, TerminalSessionUuid, UserId},
    mesh::{
        LinkPath, MachineMetric, MachinePair, MeshLink, MetricRollup, PingRun, RollupSize, TerminalEndReason,
        TerminalSession,
    },
    store::{MeshLinkStore, MetricsStore, PingStore, StoreResult, TerminalStore},
    time::{Stamp, Timestamp},
    types::{Bytes, Millis},
};
use sqlx::types::Json;

use crate::{SqliteStore, db};

/// Every column `MeshLink` reads.
const LINK: &str =
    "id, pool_id, machine_a_id, machine_b_id, path, last_handshake_at, latency_ms, rx_bytes, tx_bytes, updated_at";

/// Every column `MachineMetric` reads.
const METRIC: &str = "machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c, swap_used_bytes, \
     net_rx_bytes, net_tx_bytes";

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
        run!(&self.pool, |p| {
            sqlx::query(
            "INSERT INTO mesh_links (pool_id, machine_a_id, machine_b_id, path, last_handshake_at, rx_bytes, tx_bytes, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (machine_a_id, machine_b_id) \
             DO UPDATE SET path = excluded.path, last_handshake_at = excluded.last_handshake_at, \
                 rx_bytes = excluded.rx_bytes, tx_bytes = excluded.tx_bytes, updated_at = excluded.updated_at",
        )
        .bind(pool)
        .bind(pair.a())
        .bind(pair.b())
        .bind(path)
        .bind(last_handshake_at)
        .bind(rx)
        .bind(tx)
        .bind(Stamp(now))
        .execute(p)
        .await
        .map_err(db)?;
            Ok(())
        })
    }

    async fn set_latency(&self, pair: MachinePair, ms: Millis) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query("UPDATE mesh_links SET latency_ms = $1 WHERE machine_a_id = $2 AND machine_b_id = $3")
                .bind(ms)
                .bind(pair.a())
                .bind(pair.b())
                .execute(p)
                .await
                .map_err(db)?;
            Ok(())
        })
    }

    async fn links(&self, pool: PoolId) -> StoreResult<Vec<MeshLink>> {
        run!(&self.pool, |p| {
            // A removed machine's links go with it.
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {LINK} \
             FROM mesh_links \
             WHERE pool_id = $1 \
               AND machine_a_id IN (SELECT id FROM machines WHERE removed_at IS NULL) \
               AND machine_b_id IN (SELECT id FROM machines WHERE removed_at IS NULL) \
             ORDER BY machine_a_id, machine_b_id"
            )))
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }
}

impl MetricsStore for SqliteStore {
    async fn record_metric(&self, m: MachineMetric) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO machine_metrics ({METRIC}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT DO NOTHING"
            )))
            .bind(m.machine_id)
            .bind(m.recorded_at)
            .bind(m.cpu_pct)
            .bind(m.load_1m)
            .bind(m.mem_used_bytes)
            .bind(m.disk_used_bytes)
            .bind(m.temp_c)
            .bind(m.swap_used_bytes)
            .bind(m.net_rx_bytes)
            .bind(m.net_tx_bytes)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(())
        })
    }

    async fn roll_up(&self, size: RollupSize, from: Timestamp, to: Timestamp) -> StoreResult<u64> {
        // Both databases: integer division buckets, CAST keeps Postgres from returning NUMERIC.
        let sql = match size {
            RollupSize::Minute => {
                "INSERT INTO metric_rollups (machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, \
                 disk_used_max, net_rx_bytes, net_tx_bytes) \
             SELECT machine_id, 'minute', recorded_at - (recorded_at % 60), CAST(AVG(cpu_pct) AS DOUBLE PRECISION), \
                 MAX(cpu_pct), CAST(AVG(mem_used_bytes) AS BIGINT), MAX(disk_used_bytes), \
                 CAST(SUM(net_rx_bytes) AS BIGINT), CAST(SUM(net_tx_bytes) AS BIGINT) \
             FROM machine_metrics \
             WHERE recorded_at >= $1 AND recorded_at < $2 \
             GROUP BY machine_id, recorded_at - (recorded_at % 60) \
             ON CONFLICT (machine_id, size, bucket_at) DO UPDATE SET cpu_avg = excluded.cpu_avg, \
                 cpu_max = excluded.cpu_max, mem_used_avg = excluded.mem_used_avg, \
                 disk_used_max = excluded.disk_used_max, net_rx_bytes = excluded.net_rx_bytes, \
                 net_tx_bytes = excluded.net_tx_bytes"
            }
            RollupSize::Hour => {
                "INSERT INTO metric_rollups (machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, \
                 disk_used_max, net_rx_bytes, net_tx_bytes) \
             SELECT machine_id, 'hour', bucket_at - (bucket_at % 3600), CAST(AVG(cpu_avg) AS DOUBLE PRECISION), \
                 MAX(cpu_max), CAST(AVG(mem_used_avg) AS BIGINT), MAX(disk_used_max), \
                 CAST(SUM(net_rx_bytes) AS BIGINT), CAST(SUM(net_tx_bytes) AS BIGINT) \
             FROM metric_rollups \
             WHERE size = 'minute' AND bucket_at >= $1 AND bucket_at < $2 \
             GROUP BY machine_id, bucket_at - (bucket_at % 3600) \
             ON CONFLICT (machine_id, size, bucket_at) DO UPDATE SET cpu_avg = excluded.cpu_avg, \
                 cpu_max = excluded.cpu_max, mem_used_avg = excluded.mem_used_avg, \
                 disk_used_max = excluded.disk_used_max, net_rx_bytes = excluded.net_rx_bytes, \
                 net_tx_bytes = excluded.net_tx_bytes"
            }
        };
        run!(&self.pool, |p| {
            let done = sqlx::query(sql).bind(from).bind(to).execute(p).await.map_err(db)?;
            Ok(done.rows_affected())
        })
    }

    async fn rollups(&self, machine: MachineId, size: RollupSize, since: Timestamp) -> StoreResult<Vec<MetricRollup>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT bucket_at, cpu_avg, cpu_max, mem_used_avg, disk_used_max, net_rx_bytes, net_tx_bytes \
             FROM metric_rollups \
             WHERE machine_id = $1 AND size = $2 AND bucket_at >= $3 \
             ORDER BY bucket_at",
            )
            .bind(machine)
            .bind(size)
            .bind(since)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn prune_rollups(&self, size: RollupSize, before: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query("DELETE FROM metric_rollups WHERE size = $1 AND bucket_at < $2")
                .bind(size)
                .bind(before)
                .execute(p)
                .await
                .map_err(db)?;
            Ok(done.rows_affected())
        })
    }

    async fn metrics(&self, machine: MachineId, since: Timestamp) -> StoreResult<Vec<MachineMetric>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {METRIC} FROM machine_metrics WHERE machine_id = $1 AND recorded_at >= $2 ORDER BY recorded_at"
            )))
            .bind(machine)
            .bind(since)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn prune_metrics(&self, before: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query("DELETE FROM machine_metrics WHERE recorded_at < $1")
                .bind(before)
                .execute(p)
                .await
                .map_err(db)?;
            Ok(done.rows_affected())
        })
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
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
            "INSERT INTO ping_runs (uuid, from_machine_id, to_machine_id, requested_by, sent, received, created_at) \
             VALUES ($1, $2, $3, $4, $5, 0, $6) \
             RETURNING {PING}"
        )))
        .bind(PingRunUuid::new())
        .bind(from)
        .bind(to)
        .bind(by)
        .bind(i64::from(count))
        .bind(Stamp(now))
        .fetch_one(p)
        .await
        .map_err(db)
        })
    }

    async fn finish_ping(
        &self,
        run: PingRunId,
        from: Option<MachineId>,
        replies: &[Option<f64>],
    ) -> StoreResult<Option<PingRun>> {
        run!(&self.pool, |p| {
            let got: Vec<f64> = replies.iter().flatten().copied().collect();
            #[allow(clippy::cast_precision_loss)] // at most 10 packets
            let avg = (!got.is_empty()).then(|| got.iter().sum::<f64>() / got.len() as f64);
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "UPDATE ping_runs \
             SET sent = $1, received = $2, avg_ms = $3, replies = $4 \
             WHERE id = $5 AND replies IS NULL AND (CAST($6 AS BIGINT) IS NULL OR from_machine_id = $6) \
             RETURNING {PING}"
            )))
            .bind(i64::try_from(replies.len()).unwrap_or(i64::MAX))
            .bind(i64::try_from(got.len()).unwrap_or(i64::MAX))
            .bind(avg)
            .bind(Json(replies))
            .bind(run)
            .bind(from)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
    }

    async fn unanswered_pings(&self, now: Timestamp, grace: i64) -> StoreResult<Vec<PingRun>> {
        // `created_at` is a Laravel timestamp; the arithmetic is in unix seconds.
        let created = match self.pool {
            crate::Pool::Sqlite(_) => "UNIXEPOCH(created_at)",
            crate::Pool::Postgres(_) => "EXTRACT(EPOCH FROM created_at)",
        };
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {PING} \
             FROM ping_runs \
             WHERE replies IS NULL AND {created} + sent + $2 <= $1"
            )))
            .bind(now)
            .bind(grace)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn latest_ping(&self, to: MachineId) -> StoreResult<Option<PingRun>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {PING} FROM ping_runs WHERE to_machine_id = $1 ORDER BY id DESC LIMIT 1"
            )))
            .bind(to)
            .fetch_optional(p)
            .await
            .map_err(db)
        })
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
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
            "INSERT INTO terminal_sessions (uuid, machine_id, user_id, unix_user, started_at) VALUES ($1, $2, $3, $4, $5) RETURNING {TERMINAL}"
        )))
        .bind(TerminalSessionUuid::new())
        .bind(machine)
        .bind(user)
        .bind(unix_user)
        .bind(now)
        .fetch_one(p)
        .await
        .map_err(db)
        })
    }

    async fn close_terminal(
        &self,
        session: TerminalSessionId,
        reason: TerminalEndReason,
        now: Timestamp,
    ) -> StoreResult<bool> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE terminal_sessions SET ended_at = $1, end_reason = $2 WHERE id = $3 AND ended_at IS NULL",
            )
            .bind(now)
            .bind(reason)
            .bind(session)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected() == 1)
        })
    }

    async fn terminal(&self, uuid: TerminalSessionUuid) -> StoreResult<Option<TerminalSession>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!("SELECT {TERMINAL} FROM terminal_sessions WHERE uuid = $1")))
                .bind(uuid)
                .fetch_optional(p)
                .await
                .map_err(db)
        })
    }

    async fn open_terminals(&self, user: UserId) -> StoreResult<Vec<TerminalSession>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {TERMINAL} FROM terminal_sessions WHERE user_id = $1 AND ended_at IS NULL ORDER BY id DESC"
            )))
            .bind(user)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn close_all_terminals(&self, now: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE terminal_sessions SET ended_at = $1, end_reason = 'disconnected' WHERE ended_at IS NULL",
            )
            .bind(now)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected())
        })
    }
}
