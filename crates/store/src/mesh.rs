use domain::{
    ids::{MachineId, PingRunId, PingRunUuid, PoolId, TerminalSessionId, TerminalSessionUuid, UserId},
    mesh::{
        LinkPath, MachineMetric, MachinePair, MeshLink, MetricRollup, PingRun, RollupSize, TerminalEndReason,
        TerminalSession,
    },
    store::{MeshLinkStore, MetricsStore, PingStore, StoreResult, TerminalStore},
    time::Timestamp,
    types::{Bytes, Millis},
};
use laravel::{db, model::row};
use sqlx::types::Json;

use crate::{
    SqliteStore, db as sqlx_db,
    models::{
        self,
        machines::Machine,
        mesh::{self as m},
        metrics as mm,
    },
};

/// Every column `PingRun` reads.
const PING: &str =
    "id, uuid, from_machine_id, to_machine_id, requested_by, sent, received, avg_ms, replies, created_at";

/// Machines that haven't been removed, as a subquery of their ids.
fn live_machines() -> db::Builder {
    Machine::query().filter(Machine::removed_at.is_null()).select_column(Machine::id)
}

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
        self.in_app(async move {
            m::MeshLink::upsert(
                [row!(m::MeshLink {
                    pool_id: pool,
                    machine_a_id: pair.a().0,
                    machine_b_id: pair.b().0,
                    path,
                    last_handshake_at,
                    rx_bytes: rx.0,
                    tx_bytes: tx.0,
                    updated_at: now.to_laravel(),
                })],
                [m::MeshLink::machine_a_id, m::MeshLink::machine_b_id],
                (m::MeshLink::path, m::MeshLink::last_handshake_at, m::MeshLink::rx_bytes, m::MeshLink::tx_bytes),
            )
            .await
            .map_err(models::db)?;
            Ok(())
        })
        .await
    }

    async fn set_latency(&self, pair: MachinePair, ms: Millis) -> StoreResult<()> {
        self.in_app(async move {
            m::MeshLink::query()
                .filter(m::MeshLink::machine_a_id.eq(pair.a().0) & m::MeshLink::machine_b_id.eq(pair.b().0))
                .update_values(db::values! { latency_ms: ms.0, updated_at: db::col("updated_at") })
                .await
                .map_err(models::db)?;
            Ok(())
        })
        .await
    }

    async fn links(&self, pool: PoolId) -> StoreResult<Vec<MeshLink>> {
        self.in_app(async move {
            // A removed machine's links go with it.
            let links = m::MeshLink::query()
                .filter(m::MeshLink::pool_id.eq(pool))
                .filter(m::MeshLink::machine_a_id.is_in(live_machines()))
                .filter(m::MeshLink::machine_b_id.is_in(live_machines()))
                .order_by(m::MeshLink::machine_a_id)
                .order_by(m::MeshLink::machine_b_id)
                .get()
                .await
                .map_err(models::db)?;
            Ok(links.into_iter().map(Into::into).collect())
        })
        .await
    }
}

impl MetricsStore for SqliteStore {
    async fn record_metric(&self, s: MachineMetric) -> StoreResult<()> {
        self.in_app(async move {
            // The first sample for a (machine, second) wins: the conflict "updates" the key to
            // itself, as `ON CONFLICT DO NOTHING` did (a model upsert needs an update column).
            mm::MachineMetric::upsert(
                [row!(mm::MachineMetric {
                    machine_id: s.machine_id.0,
                    recorded_at: s.recorded_at,
                    cpu_pct: s.cpu_pct,
                    load_1m: s.load_1m,
                    mem_used_bytes: s.mem_used_bytes.map(|b| b.0),
                    disk_used_bytes: s.disk_used_bytes.map(|b| b.0),
                    temp_c: s.temp_c,
                    swap_used_bytes: s.swap_used_bytes.map(|b| b.0),
                    net_rx_bytes: s.net_rx_bytes.map(|b| b.0),
                    net_tx_bytes: s.net_tx_bytes.map(|b| b.0),
                })],
                (mm::MachineMetric::machine_id, mm::MachineMetric::recorded_at),
                (mm::MachineMetric::machine_id,),
            )
            .await
            .map_err(models::db)?;
            Ok(())
        })
        .await
    }

    async fn roll_up(&self, size: RollupSize, from: Timestamp, to: Timestamp) -> StoreResult<u64> {
        // Raw (crates/store/RAW_SQL.md): one `INSERT … SELECT … GROUP BY … ON CONFLICT DO
        // UPDATE`; the builder's `insert_using` has no conflict clause.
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
            let done = sqlx::query(sql).bind(from).bind(to).execute(p).await.map_err(sqlx_db)?;
            Ok(done.rows_affected())
        })
    }

    async fn rollups(&self, machine: MachineId, size: RollupSize, since: Timestamp) -> StoreResult<Vec<MetricRollup>> {
        self.in_app(async move {
            let rows = mm::MetricRollup::query()
                .filter(
                    mm::MetricRollup::machine_id.eq(machine.0)
                        & mm::MetricRollup::size.eq(size)
                        & mm::MetricRollup::bucket_at.ge(since),
                )
                .order_by(mm::MetricRollup::bucket_at)
                .get()
                .await
                .map_err(models::db)?;
            Ok(rows.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn prune_rollups(&self, size: RollupSize, before: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            mm::MetricRollup::query()
                .filter(mm::MetricRollup::size.eq(size) & mm::MetricRollup::bucket_at.lt(before))
                .delete()
                .await
                .map_err(models::db)
        })
        .await
    }

    async fn metrics(&self, machine: MachineId, since: Timestamp) -> StoreResult<Vec<MachineMetric>> {
        self.in_app(async move {
            let rows = mm::MachineMetric::query()
                .filter(mm::MachineMetric::machine_id.eq(machine.0) & mm::MachineMetric::recorded_at.ge(since))
                .order_by(mm::MachineMetric::recorded_at)
                .get()
                .await
                .map_err(models::db)?;
            Ok(rows.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn prune_metrics(&self, before: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            mm::MachineMetric::query()
                .filter(mm::MachineMetric::recorded_at.lt(before))
                .delete()
                .await
                .map_err(models::db)
        })
        .await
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
        self.in_app(async move {
            let run = m::PingRun::create()
                .uuid(PingRunUuid::new())
                .from_machine_id(from.map(|m| m.0))
                .to_machine_id(to.0)
                .requested_by(by)
                .sent(i64::from(count))
                .received(0)
                .created_at(now.to_laravel())
                .await
                .map_err(models::db)?;
            Ok(run.into())
        })
        .await
    }

    async fn finish_ping(
        &self,
        run: PingRunId,
        from: Option<MachineId>,
        replies: &[Option<f64>],
    ) -> StoreResult<Option<PingRun>> {
        // Raw (crates/store/RAW_SQL.md): one `UPDATE … RETURNING` that only the first answer
        // wins; the builder has no `RETURNING`, and a read after would be a second statement.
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
            .map_err(sqlx_db)
        })
    }

    async fn unanswered_pings(&self, now: Timestamp, grace: i64) -> StoreResult<Vec<PingRun>> {
        self.in_app(async move {
            // `created_at` is a Laravel timestamp; the arithmetic is in unix seconds.
            let now = now.0;
            let due = match self.pool {
                crate::Pool::Sqlite(_) => db::raw!("UNIXEPOCH(created_at) + sent + {grace} <= {now}"),
                crate::Pool::Postgres(_) => db::raw!("EXTRACT(EPOCH FROM created_at) + sent + {grace} <= {now}"),
            };
            let runs = m::PingRun::query()
                .filter(m::PingRun::replies.is_null())
                .filter(due)
                .get()
                .await
                .map_err(models::db)?;
            Ok(runs.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn latest_ping(&self, to: MachineId) -> StoreResult<Option<PingRun>> {
        self.in_app(async move {
            let run = m::PingRun::query()
                .filter(m::PingRun::to_machine_id.eq(to.0))
                .order_by(m::PingRun::id.desc())
                .first()
                .await
                .map_err(models::db)?;
            Ok(run.map(Into::into))
        })
        .await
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
        self.in_app(async move {
            let session = m::TerminalSession::create()
                .uuid(TerminalSessionUuid::new())
                .machine_id(machine.0)
                .user_id(user)
                .unix_user(unix_user)
                .started_at(now)
                .await
                .map_err(models::db)?;
            Ok(session.into())
        })
        .await
    }

    async fn close_terminal(
        &self,
        session: TerminalSessionId,
        reason: TerminalEndReason,
        now: Timestamp,
    ) -> StoreResult<bool> {
        self.in_app(async move {
            let done = m::TerminalSession::query()
                .filter(m::TerminalSession::id.eq(session.0) & m::TerminalSession::ended_at.is_null())
                .update()
                .ended_at(Some(now))
                .end_reason(Some(reason))
                .await
                .map_err(models::db)?;
            Ok(done == 1)
        })
        .await
    }

    async fn terminal(&self, uuid: TerminalSessionUuid) -> StoreResult<Option<TerminalSession>> {
        self.in_app(async move {
            let session = m::TerminalSession::query()
                .filter(m::TerminalSession::uuid.eq(uuid))
                .first()
                .await
                .map_err(models::db)?;
            Ok(session.map(Into::into))
        })
        .await
    }

    async fn open_terminals(&self, user: UserId) -> StoreResult<Vec<TerminalSession>> {
        self.in_app(async move {
            let sessions = m::TerminalSession::query()
                .filter(m::TerminalSession::user_id.eq(user) & m::TerminalSession::ended_at.is_null())
                .order_by(m::TerminalSession::id.desc())
                .get()
                .await
                .map_err(models::db)?;
            Ok(sessions.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn close_all_terminals(&self, now: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            m::TerminalSession::query()
                .filter(m::TerminalSession::ended_at.is_null())
                .update()
                .ended_at(Some(now))
                .end_reason(Some(TerminalEndReason::Disconnected))
                .await
                .map_err(models::db)
        })
        .await
    }
}
