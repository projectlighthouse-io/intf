//! Timings for the hot write paths (the models plan's wave 10): presence upserts, metric
//! inserts, the minute rollup and log appends, 10k rows each. Does nothing unless
//! `INTF_BENCH=1`; then it prints the timings:
//!
//! ```sh
//! INTF_BENCH=1 cargo test -p store --test hot_paths -- --nocapture
//! INTF_BENCH=1 TEST_DATABASE_URL=postgres://… cargo test -p store --test hot_paths -- --nocapture
//! ```
//!
//! A SQLite file (WAL), as intf runs it, or a fresh Postgres database.

mod common;

use std::time::{Duration, Instant};

use common::{NOW, file, new_machine, new_pool};
use domain::{
    logs::{LogLevel, LogSourceKind, NewLogLine},
    machines::PresenceUpdate,
    mesh::{MachineMetric, RollupSize},
    store::{LogStore, MachineStore, MetricsStore, PoolStore},
    time::Timestamp,
    types::Bytes,
};

const MACHINES: u8 = 100;
/// Rows per path.
const ROWS: usize = 10_000;
/// Lines per `append_logs` call, as an agent batches them.
const BATCH: usize = 100;

#[laravel::test(app = common::file_app)]
async fn hot_paths() {
    if std::env::var("INTF_BENCH").as_deref() != Ok("1") {
        return;
    }
    let db = file("bench").await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let mut machines = Vec::new();
    for n in 0..MACHINES {
        machines.push(db.store.add_machine(new_machine(p.id, &format!("m{n}"), n), NOW).await.expect("machine").id);
    }
    let rounds = ROWS / machines.len();

    let start = Instant::now();
    for round in 0..rounds {
        for &m in &machines {
            let update = PresenceUpdate {
                wg_endpoint: Some("81.2.3.4:41641".parse().expect("endpoint")),
                public_ip: Some("81.2.3.4".parse().expect("ip")),
                behind_nat: round % 2 == 0,
                last_handshake_at: Some(NOW),
            };
            db.store.record_presence(m, update, Timestamp(NOW.0 + secs(round))).await.expect("presence");
        }
    }
    let presence = start.elapsed();

    let start = Instant::now();
    for round in 0..rounds {
        for &m in &machines {
            let sample = MachineMetric {
                machine_id: m,
                recorded_at: Timestamp(NOW.0 + secs(round)),
                cpu_pct: Some(12.5),
                load_1m: Some(0.5),
                mem_used_bytes: Some(Bytes(1 << 30)),
                disk_used_bytes: Some(Bytes(1 << 34)),
                temp_c: None,
                swap_used_bytes: Some(Bytes(0)),
                net_rx_bytes: Some(Bytes(1000)),
                net_tx_bytes: Some(Bytes(2000)),
            };
            db.store.record_metric(sample).await.expect("metric");
        }
    }
    let metrics = start.elapsed();

    let start = Instant::now();
    let rolled =
        db.store.roll_up(RollupSize::Minute, Timestamp(NOW.0 - 60), Timestamp(NOW.0 + 3600)).await.expect("rollup");
    let rollup = start.elapsed();

    let source =
        db.store.create_log_source(machines[0], LogSourceKind::File, "/var/log/app.log", NOW).await.expect("src");
    let start = Instant::now();
    for batch in 0..ROWS / BATCH {
        let lines: Vec<_> = (0..BATCH)
            .map(|i| NewLogLine {
                logged_at: Timestamp(NOW.0 + secs(batch)),
                level: LogLevel::Info,
                message: format!("GET /index.html 200 #{i}"),
            })
            .collect();
        db.store.append_logs(source.id, &lines, 0, None).await.expect("append");
    }
    let logs = start.elapsed();

    let driver = if common::postgres_url().is_some() { "Postgres" } else { "SQLite" };
    println!("hot paths on {driver}, {ROWS} rows each:");
    println!("  presence upsert: {} ({} calls)", show(presence), ROWS);
    println!("  metric insert:   {} ({} calls)", show(metrics), ROWS);
    println!("  minute rollup:   {} (one call over {ROWS} samples, {rolled} rollup rows)", show(rollup));
    println!("  log append:      {} ({} calls of {BATCH} lines)", show(logs), ROWS / BATCH);
}

fn secs(n: usize) -> i64 {
    i64::try_from(n).expect("small")
}

fn show(d: Duration) -> String {
    format!("{:>7.1} ms", d.as_secs_f64() * 1000.0)
}
