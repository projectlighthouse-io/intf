//! Log sources and lines against the real schema, full-text search included.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    logs::{LogLevel, LogQuery, LogSourceKind, NewLogLine},
    store::{LogStore, MachineStore, PoolStore, StoreError},
    time::Timestamp,
};

fn line(at: i64, level: LogLevel, message: &str) -> NewLogLine {
    NewLogLine { logged_at: Timestamp(NOW.0 + at), level, message: message.into() }
}

#[laravel::test(app = common::memory_app)]
async fn sources_lines_search_tail_and_retention() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let vm = db.store.add_machine(new_machine(p.id, "vm", 1), NOW).await.expect("vm");
    let other = db.store.add_machine(new_machine(p.id, "mac", 2), NOW).await.expect("mac");
    let nginx =
        db.store.create_log_source(vm.id, LogSourceKind::JournaldUnit, "nginx.service", NOW).await.expect("nginx");
    let sshd = db.store.create_log_source(vm.id, LogSourceKind::JournaldUnit, "ssh.service", NOW).await.expect("ssh");
    let theirs =
        db.store.create_log_source(other.id, LogSourceKind::File, "/var/log/system.log", NOW).await.expect("mac");
    assert!(matches!(
        db.store.create_log_source(vm.id, LogSourceKind::JournaldUnit, "nginx.service", NOW).await,
        Err(StoreError::Taken("target"))
    ));

    let lines = [
        line(1, LogLevel::Info, "GET /index.html 200"),
        line(2, LogLevel::Error, "upstream timed out: 502 Bad Gateway"),
        line(3, LogLevel::Warning, "worker connections are not enough"),
    ];
    db.store.append_logs(nginx.id, &lines, 2, None).await.expect("append");
    db.store
        .append_logs(sshd.id, &[line(4, LogLevel::Notice, "Accepted publickey for sam")], 0, None)
        .await
        .expect("ssh");
    db.store
        .append_logs(theirs.id, &[line(5, LogLevel::Error, "Bad Gateway elsewhere")], 0, Some("not allowed"))
        .await
        .expect("mac");

    let store = &db.store;
    let all = |q: LogQuery| async move { store.logs(vm.id, &LogQuery { limit: 100, ..q }).await.expect("logs") };
    let got = all(LogQuery::default()).await;
    assert_eq!(
        got.iter().map(|l| l.message.as_str()).collect::<Vec<_>>()[0],
        "Accepted publickey for sam",
        "newest first"
    );
    assert_eq!(got.len(), 4, "only this machine's");
    assert_eq!(all(LogQuery { source: Some(sshd.id), ..LogQuery::default() }).await.len(), 1);
    assert_eq!(all(LogQuery { min_level: Some(LogLevel::Warning), ..LogQuery::default() }).await.len(), 2);
    let found = all(LogQuery { search: Some("bad gateway".into()), ..LogQuery::default() }).await;
    assert_eq!(found.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(), ["upstream timed out: 502 Bad Gateway"]);
    assert!(
        all(LogQuery { search: Some("\"nonsense OR (".into()), ..LogQuery::default() }).await.is_empty(),
        "query syntax is just text"
    );
    let tail = all(LogQuery { after: Some(got[1].id), ..LogQuery::default() }).await;
    assert_eq!(tail.len(), 1, "the tail sees only newer lines");
    assert_eq!(all(LogQuery { since: Some(Timestamp(NOW.0 + 3)), ..LogQuery::default() }).await.len(), 2);

    let sources = db.store.log_sources(vm.id).await.expect("sources");
    assert_eq!((sources[0].dropped_lines, sources[0].error.clone()), (2, None));
    assert_eq!(db.store.log_sources(other.id).await.expect("sources")[0].error.as_deref(), Some("not allowed"));

    assert_eq!(db.store.prune_logs(p.id, Timestamp(NOW.0 + 3)).await.expect("prune"), 2, "only older lines");
    db.store.delete_log_source(nginx.id).await.expect("source gone");
    assert_eq!(all(LogQuery::default()).await.len(), 1, "the ssh line is left");
    let worker = all(LogQuery { search: Some("worker".into()), ..LogQuery::default() }).await;
    assert!(worker.is_empty(), "the index forgets deleted lines");
    assert_eq!(db.store.prune_logs(p.id, Timestamp(NOW.0 + 10)).await.expect("prune"), 2, "every machine of the pool");
    let mac = db.store.logs(other.id, &LogQuery { limit: 10, ..LogQuery::default() }).await.expect("mac");
    assert!(mac.is_empty());
}
