//! Machine store against the real schema.

mod common;

use common::{NOW, file, memory, new_machine, new_pool, slug};
use domain::{
    ids::MachineUuid,
    machines::{Arch, MachineFacts, MachineStatus, PresenceUpdate},
    store::{MachineStore, PoolStore, StoreError},
    time::Timestamp,
};

#[laravel::test(app = common::memory_app)]
async fn machines_get_addresses_in_order_and_reuse_freed_ones() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    let b = db.store.add_machine(new_machine(p.id, "b", 2), NOW).await.expect("b");
    assert_eq!((a.mesh_ip.to_string(), b.mesh_ip.to_string()), ("10.80.0.1".into(), "10.80.0.2".into()));
    assert_eq!(a.status, MachineStatus::Joining);

    db.store.remove_machine(a.id, NOW).await.expect("remove");
    let c = db.store.add_machine(new_machine(p.id, "a", 3), NOW).await.expect("name and ip free again");
    assert_eq!(c.mesh_ip, a.mesh_ip);
}

#[laravel::test(app = common::memory_app)]
async fn name_and_key_are_unique() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    assert!(matches!(db.store.add_machine(new_machine(p.id, "pi", 2), NOW).await, Err(StoreError::Taken("name"))));
    assert!(matches!(
        db.store.add_machine(new_machine(p.id, "mac", 1), NOW).await,
        Err(StoreError::Taken("wg_public_key"))
    ));
}

#[laravel::test(app = common::memory_app)]
async fn pool_full() {
    let db = memory().await;
    let mut new = new_pool(db.team, "tiny");
    new.network = domain::pools::PoolNetwork::Next { prefix_len: 30 }; // two hosts
    let p = db.store.create_pool(new, NOW).await.expect("pool");
    db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    db.store.add_machine(new_machine(p.id, "b", 2), NOW).await.expect("b");
    assert!(matches!(db.store.add_machine(new_machine(p.id, "c", 3), NOW).await, Err(StoreError::PoolFull)));
}

#[laravel::test(app = common::memory_app)]
async fn deleted_pool_takes_no_machines() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    db.store.delete_pool(p.id, NOW).await.expect("DELETE");
    assert!(matches!(db.store.add_machine(new_machine(p.id, "a", 1), NOW).await, Err(StoreError::NotFound)));
}

#[laravel::test(app = common::memory_app)]
async fn lookups_are_scoped_to_the_pool() {
    let db = memory().await;
    let home = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("home");
    let cloud = db.store.create_pool(new_pool(db.team, "cloud"), NOW).await.expect("cloud");
    let m = db.store.add_machine(new_machine(home.id, "pi", 1), NOW).await.expect("pi");
    assert_eq!(db.store.machine(home.id, m.uuid).await.expect("found").id, m.id);
    assert!(matches!(db.store.machine(cloud.id, m.uuid).await, Err(StoreError::NotFound)));
    assert!(matches!(db.store.machine(home.id, MachineUuid::new()).await, Err(StoreError::NotFound)));
}

#[laravel::test(app = common::memory_app)]
async fn labels_are_saved() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let mut new = new_machine(p.id, "pi", 1);
    new.labels = vec![slug("home"), slug("storage"), slug("home")];
    let m = db.store.add_machine(new, NOW).await.expect("pi");
    let labels: Vec<String> = store::run!(&db.pool, |p| {
        sqlx::query_scalar("SELECT label FROM machine_labels WHERE machine_id = $1 ORDER BY label")
            .bind(m.id)
            .fetch_all(p)
            .await
    })
    .expect("labels");
    assert_eq!(labels, ["home", "storage"]);
}

#[laravel::test(app = common::memory_app)]
async fn status_presence_and_offline_detection() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");

    db.store.set_status(m.id, MachineStatus::Online, NOW).await.expect("online");
    let update = PresenceUpdate {
        wg_endpoint: Some("81.2.3.4:41641".parse().expect("endpoint")),
        public_ip: Some("81.2.3.4".parse().expect("ip")),
        behind_nat: false,
        last_handshake_at: Some(NOW),
    };
    db.store.record_presence(m.id, update.clone(), NOW).await.expect("heartbeat");

    let list = db.store.machines(p.id).await.expect("machines");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].machine.joined_at, Some(NOW), "joined_at set on first online");
    assert_eq!(list[0].presence.wg_endpoint, update.wg_endpoint);
    assert_eq!(list[0].presence.last_seen_at, Some(NOW));
    assert!(!list[0].presence.behind_nat);

    // Not stale yet at the cutoff, stale after.
    assert!(db.store.mark_stale_offline(NOW).await.expect("check").is_empty());
    let later = Timestamp(NOW.0 + 1);
    assert_eq!(db.store.mark_stale_offline(later).await.expect("check"), [(m.id, p.id)]);
    assert!(db.store.mark_stale_offline(later).await.expect("again").is_empty(), "only online ones flip");
    let gone = db.store.machines(p.id).await.expect("machines");
    assert_eq!(gone[0].presence.offline_since, Some(NOW), "offline since the last heartbeat");

    db.store.set_status(m.id, MachineStatus::Online, Timestamp(NOW.0 + 50)).await.expect("back");
    assert_eq!(db.store.machine(p.id, m.uuid).await.expect("m").joined_at, Some(NOW), "joined_at kept");
}

#[laravel::test(app = common::memory_app)]
async fn facts_upsert() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    assert_eq!(db.store.facts(m.id).await.expect("none"), None);

    let mut facts = MachineFacts {
        machine_id: m.id,
        arch: Some(Arch::Aarch64),
        os: Some("Debian 12".into()),
        kernel: None,
        agent_version: Some("0.4.1".parse().expect("version")),
        cpu_cores: Some(4),
        memory_bytes: None,
        disk_bytes: None,
        terminal_users: sqlx::types::Json(vec!["sam".into()]),
        reported_at: NOW,
        booted_at: Some(Timestamp(NOW.0 - 600)),
    };
    db.store.save_facts(facts.clone()).await.expect("save");
    facts.os = Some("Debian 13".into());
    db.store.save_facts(facts.clone()).await.expect("UPDATE");
    assert_eq!(db.store.facts(m.id).await.expect("facts"), Some(facts));
}

#[laravel::test(app = common::file_app)]
async fn concurrent_joins_get_distinct_addresses() {
    let db = file("ipam-race").await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let tasks: Vec<_> = (0..20u8)
        .map(|n| {
            let store = db.store.clone();
            let new = new_machine(p.id, &format!("m{n}"), n);
            laravel::task::spawn(async move { store.add_machine(new, NOW).await })
        })
        .collect();
    let mut ips = Vec::new();
    for t in tasks {
        ips.push(t.await.expect("task").expect("added").mesh_ip);
    }
    ips.sort();
    ips.dedup();
    assert_eq!(ips.len(), 20);
}

#[laravel::test(app = common::memory_app)]
async fn agent_credentials_find_live_machines_only() {
    use domain::types::TokenHash;
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    let hash = TokenHash(vec![7; 32]);
    assert!(db.store.machine_by_agent_secret(&hash).await.expect("db").is_none());
    db.store.set_agent_secret(m.id, &hash).await.expect("set");
    assert_eq!(db.store.machine_by_agent_secret(&hash).await.expect("db").map(|m| m.id), Some(m.id));
    db.store.remove_machine(m.id, NOW).await.expect("remove");
    assert!(db.store.machine_by_agent_secret(&hash).await.expect("db").is_none(), "removed machines can't connect");
}

#[laravel::test(app = common::memory_app)]
async fn agent_connections_open_and_close() {
    use domain::{mesh::DisconnectReason, store::AgentConnectionStore};
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    assert!(!db.store.is_connected(m.id).await.expect("db"));
    let a = db.store.open_connection(m.id, Some("0.1.0".parse().expect("v")), None, NOW).await.expect("open");
    db.store.open_connection(m.id, None, None, NOW).await.expect("open");
    db.store.close_connection(a, DisconnectReason::NetworkLost, NOW).await.expect("close");
    assert!(db.store.close_connection(a, DisconnectReason::NetworkLost, NOW).await.is_err(), "closed once");
    assert!(db.store.is_connected(m.id).await.expect("db"), "the other one is still open");
    assert_eq!(db.store.close_all_connections(NOW).await.expect("all"), 1);
    assert!(!db.store.is_connected(m.id).await.expect("db"));
}

#[laravel::test(app = common::memory_app)]
async fn edit_machine_and_labels() {
    use domain::machines::MachineEdit;
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    db.store.add_machine(new_machine(p.id, "mac", 2), NOW).await.expect("mac");
    let edit = |name: &str| MachineEdit {
        name: slug(name),
        note: Some("attic".into()),
        location: Some("home".into()),
        labels: vec![slug("storage"), slug("home")],
    };
    db.store.edit_machine(a.id, edit("pi-4")).await.expect("edit");
    let found = db.store.find_machine(a.uuid).await.expect("db").expect("machine");
    assert_eq!((found.name.as_str(), found.note.as_deref()), ("pi-4", Some("attic")));
    let labels: Vec<String> =
        db.store.labels(p.id).await.expect("labels").into_iter().map(|(_, l)| l.to_string()).collect();
    assert_eq!(labels, ["home", "storage"]);
    assert!(matches!(db.store.edit_machine(a.id, edit("mac")).await, Err(StoreError::Taken("name"))));
}

#[laravel::test(app = common::memory_app)]
async fn maintenance_starts_changes_and_ends_by_itself() {
    use domain::{machines::Maintenance, store::MaintenanceStore};
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    assert!(!m.in_maintenance(NOW));
    let until = Timestamp(NOW.0 + 3600);
    let window = Maintenance { until: Some(until), note: Some("disk swap".into()), isolated: true };
    db.store.set_maintenance(m.id, Some(window.clone()), NOW).await.expect("start");
    db.store
        .set_maintenance(m.id, Some(Maintenance { note: None, ..window }), Timestamp(NOW.0 + 10))
        .await
        .expect("change");
    let got = db.store.machine(p.id, m.uuid).await.expect("machine");
    assert_eq!(
        (got.maintenance_since, got.maintenance_until, got.maintenance_note.clone(), got.isolated),
        (Some(NOW), Some(until), None, true),
        "started stays"
    );
    assert!(got.is_isolated(NOW) && !got.in_maintenance(until), "over at its end time");

    assert!(db.store.end_expired_maintenance(Timestamp(until.0 - 1)).await.expect("db").is_empty());
    assert_eq!(db.store.end_expired_maintenance(until).await.expect("db"), vec![(m.id, p.id)]);
    let got = db.store.machine(p.id, m.uuid).await.expect("machine");
    assert_eq!((got.maintenance_since, got.isolated), (None, false));

    db.store
        .set_maintenance(m.id, Some(Maintenance { until: None, note: None, isolated: false }), NOW)
        .await
        .expect("open-ended");
    assert!(
        db.store.end_expired_maintenance(Timestamp(i64::MAX / 2)).await.expect("db").is_empty(),
        "no end time: stays"
    );
    db.store.set_maintenance(m.id, None, NOW).await.expect("end");
    assert!(!db.store.machine(p.id, m.uuid).await.expect("machine").in_maintenance(NOW));
}
