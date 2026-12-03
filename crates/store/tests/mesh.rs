//! Mesh links, metrics, pings and terminal sessions against the real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    mesh::{LinkPath, MachineMetric, MachinePair, TerminalEndReason},
    store::{MachineStore, MeshLinkStore, MetricsStore, PingStore, PoolStore, TerminalStore},
    time::Timestamp,
    types::{Bytes, Millis},
};

#[laravel::test(app = common::memory_app)]
async fn links_upsert_by_pair() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    let b = db.store.add_machine(new_machine(p.id, "b", 2), NOW).await.expect("b");
    let pair = MachinePair::new(b.id, a.id).expect("pair");
    db.store.upsert_link(p.id, pair, LinkPath::Direct, None, Bytes(1), Bytes(2), NOW).await.expect("INSERT");
    db.store.upsert_link(p.id, pair, LinkPath::Direct, Some(NOW), Bytes(10), Bytes(20), NOW).await.expect("UPDATE");
    db.store.set_latency(pair, Millis(3.5)).await.expect("latency");
    let links = db.store.links(p.id).await.expect("links");
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].machine_a_id, links[0].rx_bytes, links[0].latency_ms), (a.id, Bytes(10), Some(Millis(3.5))));

    db.store.remove_machine(b.id, NOW).await.expect("remove");
    assert!(db.store.links(p.id).await.expect("links").is_empty(), "a removed machine's links go with it");
}

#[laravel::test(app = common::memory_app)]
async fn metrics_series_and_retention() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    for (i, at) in [NOW.0 - 100, NOW.0 - 10, NOW.0].into_iter().enumerate() {
        let sample = MachineMetric {
            machine_id: m.id,
            recorded_at: Timestamp(at),
            cpu_pct: Some(10.0 * f64::from(u8::try_from(i).expect("small"))),
            load_1m: None,
            mem_used_bytes: Some(Bytes(1)),
            disk_used_bytes: None,
            temp_c: None,
            swap_used_bytes: Some(Bytes(2)),
            net_rx_bytes: Some(Bytes(100)),
            net_tx_bytes: None,
        };
        db.store.record_metric(sample.clone()).await.expect("record");
        db.store.record_metric(sample).await.expect("same second ignored");
    }
    assert_eq!(db.store.metrics(m.id, Timestamp(NOW.0 - 50)).await.expect("series").len(), 2);
    assert_eq!(db.store.prune_metrics(Timestamp(NOW.0 - 50)).await.expect("prune"), 1);
    assert_eq!(db.store.metrics(m.id, Timestamp(0)).await.expect("series").len(), 2);
}

#[laravel::test(app = common::memory_app)]
async fn rollups_sum_minutes_then_hours_and_can_be_redone() {
    use domain::mesh::RollupSize;
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    // Two samples in each of two minutes of the same hour.
    let hour: i64 = 1_800_000_000; // on an hour boundary
    for (at, cpu, rx) in [(hour + 5, 10.0, 100), (hour + 35, 30.0, 300), (hour + 65, 50.0, 50), (hour + 95, 70.0, 50)] {
        let sample = MachineMetric {
            machine_id: m.id,
            recorded_at: Timestamp(at),
            cpu_pct: Some(cpu),
            load_1m: None,
            mem_used_bytes: Some(Bytes(1000)),
            disk_used_bytes: Some(Bytes(at)),
            temp_c: None,
            swap_used_bytes: None,
            net_rx_bytes: Some(Bytes(rx)),
            net_tx_bytes: None,
        };
        db.store.record_metric(sample).await.expect("record");
    }
    let (from, to) = (Timestamp(hour), Timestamp(hour + 3600));
    assert_eq!(db.store.roll_up(RollupSize::Minute, from, to).await.expect("minutes"), 2);
    assert_eq!(db.store.roll_up(RollupSize::Minute, from, to).await.expect("again"), 2, "redone, not duplicated");
    let minutes = db.store.rollups(m.id, RollupSize::Minute, Timestamp(0)).await.expect("minutes");
    assert_eq!(minutes.len(), 2);
    assert_eq!(
        (minutes[0].cpu_avg, minutes[0].cpu_max, minutes[0].net_rx_bytes),
        (Some(20.0), Some(30.0), Some(Bytes(400)))
    );
    assert_eq!((minutes[1].disk_used_max, minutes[1].net_tx_bytes), (Some(Bytes(hour + 95)), None));

    assert_eq!(db.store.roll_up(RollupSize::Hour, from, to).await.expect("hours"), 1);
    let hours = db.store.rollups(m.id, RollupSize::Hour, Timestamp(0)).await.expect("hours");
    assert_eq!((hours[0].bucket_at, hours[0].cpu_avg, hours[0].cpu_max), (Timestamp(hour), Some(40.0), Some(70.0)));
    assert_eq!((hours[0].mem_used_avg, hours[0].net_rx_bytes), (Some(Bytes(1000)), Some(Bytes(500))));

    assert_eq!(db.store.prune_rollups(RollupSize::Minute, Timestamp(hour + 60)).await.expect("prune"), 1);
    assert_eq!(db.store.rollups(m.id, RollupSize::Hour, Timestamp(0)).await.expect("hours").len(), 1, "hours kept");
}

#[laravel::test(app = common::memory_app)]
async fn ping_runs_start_and_finish() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    let b = db.store.add_machine(new_machine(p.id, "b", 2), NOW).await.expect("b");
    let run = db.store.start_ping(Some(a.id), b.id, db.user, 4, NOW).await.expect("start");
    assert!(run.replies.is_none(), "running");
    let late = Timestamp(NOW.0 + 4 + 5);
    assert!(db.store.unanswered_pings(Timestamp(late.0 - 1), 5).await.expect("db").is_empty(), "still in time");
    assert_eq!(db.store.unanswered_pings(late, 5).await.expect("db").len(), 1);
    assert!(db.store.finish_ping(run.id, Some(b.id), &[]).await.expect("db").is_none(), "only the sender answers");
    let replies = [Some(2.0), None, Some(4.0), Some(3.0)];
    assert!(db.store.finish_ping(run.id, Some(a.id), &replies).await.expect("finish").is_some());
    assert!(db.store.finish_ping(run.id, None, &[]).await.expect("db").is_none(), "finishes once");
    assert!(db.store.unanswered_pings(late, 5).await.expect("db").is_empty());
    let done = db.store.latest_ping(b.id).await.expect("db").expect("run");
    assert_eq!((done.sent, done.received, done.avg_ms), (4, 3, Some(Millis(3.0))));
}

#[laravel::test(app = common::memory_app)]
async fn terminal_sessions() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    let s = db.store.open_terminal(m.id, db.user, "sam", NOW).await.expect("open");
    db.store.open_terminal(m.id, db.user, "root", NOW).await.expect("open");
    assert_eq!(db.store.open_terminals(db.user).await.expect("open").len(), 2);
    assert!(db.store.close_terminal(s.id, TerminalEndReason::Closed, NOW).await.expect("close"));
    assert!(
        !db.store.close_terminal(s.id, TerminalEndReason::IdleTimeout, NOW).await.expect("again keeps the first"),
        "only the first close ends it"
    );
    let s = db.store.terminal(s.uuid).await.expect("db").expect("session");
    assert_eq!(s.end_reason, Some(TerminalEndReason::Closed));
    assert_eq!(db.store.close_all_terminals(NOW).await.expect("all"), 1);
}
