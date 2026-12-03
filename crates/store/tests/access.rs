//! Access rules and firewall reports against the real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    access::{AccessMode, FirewallState, PortRange, Protocol, RuleSpec, Selector},
    store::{AccessStore, MachineStore, PoolStore, StoreError},
    time::Timestamp,
};

fn ports(list: &[&str]) -> Vec<PortRange> {
    list.iter().map(|p| p.parse().expect("range")).collect()
}

#[laravel::test(app = common::memory_app)]
async fn pools_start_allowing_all_and_switch_mode() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    assert_eq!(p.access_mode, AccessMode::AllowAll);
    db.store.set_access_mode(p.id, AccessMode::DefaultDeny).await.expect("mode");
    assert_eq!(db.store.pool_by_id(p.id).await.expect("db").expect("pool").access_mode, AccessMode::DefaultDeny);
}

#[laravel::test(app = common::memory_app)]
async fn rules_create_read_update_delete() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let mac = db.store.add_machine(new_machine(p.id, "mac", 1), NOW).await.expect("mac");
    let spec = RuleSpec {
        name: "ssh from mac".into(),
        from: Selector::Machine(mac.id),
        to: Selector::Label("db".parse().expect("label")),
        protocol: Protocol::Tcp,
        ports: ports(&["5432", "22", "22"]),
        enabled: true,
    };
    let rule = db.store.create_access_rule(p.id, spec.clone(), db.user, NOW).await.expect("new rule");
    assert_eq!((rule.from.clone(), rule.to.clone()), (spec.from.clone(), spec.to.clone()));
    assert_eq!(rule.ports, ports(&["22", "5432"]), "sorted, no duplicates");
    assert_eq!(db.store.access_rule(p.id, rule.uuid).await.expect("one"), rule);

    let other = db.store.create_pool(new_pool(db.team, "work"), NOW).await.expect("pool");
    assert!(matches!(db.store.access_rule(other.id, rule.uuid).await, Err(StoreError::NotFound)), "scoped to pool");

    let ping = RuleSpec { name: "ping".into(), from: Selector::Any, protocol: Protocol::Icmp, enabled: false, ..spec };
    let later = Timestamp(NOW.0 + 5);
    let edited = db.store.update_access_rule(rule.id, ping, later).await.expect("edit");
    assert_eq!((edited.protocol, edited.ports.len(), edited.enabled), (Protocol::Icmp, 0, false), "icmp has no ports");
    assert_eq!((edited.from, edited.created_at, edited.updated_at), (Selector::Any, NOW, later));
    assert_eq!(db.store.access_rules(p.id).await.expect("list").len(), 1);

    db.store.delete_access_rule(rule.id).await.expect("gone");
    assert!(db.store.access_rules(p.id).await.expect("list").is_empty());
    assert!(db.store.delete_access_rule(rule.id).await.is_err(), "deleted once");
}

#[laravel::test(app = common::memory_app)]
async fn firewall_reports_replace_the_last_one() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    let report = |version, error: Option<&str>, dropped| FirewallState {
        machine_id: m.id,
        rules_version: version,
        applied_at: error.is_none().then_some(NOW),
        error: error.map(str::to_owned),
        dropped_packets: dropped,
        updated_at: NOW,
    };
    db.store.save_firewall_state(report(1, None, 0)).await.expect("first");
    db.store.save_firewall_state(report(2, Some("nft: not found"), 7)).await.expect("second");
    assert_eq!(db.store.firewall_states(p.id).await.expect("states"), vec![report(2, Some("nft: not found"), 7)]);
    db.store.remove_machine(m.id, NOW).await.expect("remove");
    assert!(db.store.firewall_states(p.id).await.expect("states").is_empty(), "removed machines drop out");
}
