//! Pool store against the real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool, new_team, settings};
use domain::{
    ids::PoolUuid,
    machines::MachineStatus,
    pools::PoolNetwork,
    store::{MachineStore, PoolStore, StoreError, TeamStore},
};

#[laravel::test(app = common::memory_app)]
async fn pools_get_consecutive_slices_of_the_team_range() {
    let db = memory().await;
    assert_eq!(db.store.mesh_range(db.team).await.expect("range").to_string(), "10.80.0.0/16");

    let a = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("a");
    let b = db.store.create_pool(new_pool(db.team, "cloud"), NOW).await.expect("b");
    assert_eq!(a.mesh_cidr.to_string(), "10.80.0.0/24");
    assert_eq!(b.mesh_cidr.to_string(), "10.80.1.0/24");
    assert_eq!(a.wg_port.0, 51820);
}

#[laravel::test(app = common::memory_app)]
async fn a_deleted_pool_frees_its_slice_and_slug() {
    let db = memory().await;
    let a = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("a");
    db.store.delete_pool(a.id, NOW).await.expect("DELETE");

    let again = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("same slug again");
    assert_eq!(again.mesh_cidr, a.mesh_cidr);
    assert!(matches!(db.store.pool(db.team, a.uuid).await, Err(StoreError::NotFound)));
}

#[laravel::test(app = common::memory_app)]
async fn slug_is_unique_per_team_only() {
    let db = memory().await;
    db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("first");
    assert!(matches!(db.store.create_pool(new_pool(db.team, "home"), NOW).await, Err(StoreError::Taken("slug"))));

    let other = new_team(&db.pool).await;
    db.store.create_pool(new_pool(other, "home"), NOW).await.expect("other team may reuse it");
}

#[laravel::test(app = common::memory_app)]
async fn another_teams_pool_is_not_found() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let other = new_team(&db.pool).await;
    assert!(matches!(db.store.pool(other, p.uuid).await, Err(StoreError::NotFound)));
    assert!(matches!(db.store.pool(db.team, PoolUuid::new()).await, Err(StoreError::NotFound)));
    assert_eq!(db.store.pool(db.team, p.uuid).await.expect("own").id, p.id);
}

#[laravel::test(app = common::memory_app)]
async fn range_full() {
    let db = memory().await;
    store::run!(&db.pool, |p| {
        sqlx::query("UPDATE teams SET mesh_range = '10.80.0.0/23' WHERE id = $1")
            .bind(db.team)
            .execute(p)
            .await
            .map(drop)
    })
    .expect("shrink range");
    db.store.create_pool(new_pool(db.team, "a"), NOW).await.expect("a");
    db.store.create_pool(new_pool(db.team, "b"), NOW).await.expect("b");
    assert!(matches!(db.store.create_pool(new_pool(db.team, "c"), NOW).await, Err(StoreError::RangeFull)));
}

#[laravel::test(app = common::memory_app)]
async fn summaries_count_machines() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    db.store.add_machine(new_machine(p.id, "mac", 2), NOW).await.expect("mac");
    db.store.set_status(a.id, MachineStatus::Offline, NOW).await.expect("offline");

    let list = db.store.pools(db.team).await.expect("pools");
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].machine_count, list[0].offline_count), (2, 1));
}

#[laravel::test(app = common::memory_app)]
async fn rename_and_delete_rules() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    db.store.create_pool(new_pool(db.team, "cloud"), NOW).await.expect("cloud");

    db.store.update_pool(p.id, settings("lab")).await.expect("UPDATE");
    let updated = db.store.pool(db.team, p.uuid).await.expect("pool");
    assert_eq!((updated.slug.as_str(), updated.wg_port.0, updated.keepalive_secs.0), ("lab", 51821, 15));
    assert!(matches!(db.store.update_pool(p.id, settings("cloud")).await, Err(StoreError::Taken("slug"))));

    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("machine");
    assert!(matches!(db.store.delete_pool(p.id, NOW).await, Err(StoreError::InUse(_))));
    db.store.remove_machine(m.id, NOW).await.expect("remove");
    db.store.delete_pool(p.id, NOW).await.expect("now empty");
    assert!(matches!(db.store.delete_pool(p.id, NOW).await, Err(StoreError::NotFound)));
}

#[laravel::test(app = common::memory_app)]
async fn hub_must_be_a_machine_of_the_pool() {
    let db = memory().await;
    let home = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("home");
    let cloud = db.store.create_pool(new_pool(db.team, "cloud"), NOW).await.expect("cloud");
    let droplet = db.store.add_machine(new_machine(cloud.id, "droplet", 1), NOW).await.expect("droplet");

    assert!(matches!(db.store.set_hub(home.id, Some(droplet.id)).await, Err(StoreError::NotFound)));
    db.store.set_hub(cloud.id, Some(droplet.id)).await.expect("hub");
    assert_eq!(db.store.pool(db.team, cloud.uuid).await.expect("pool").hub_machine_id, Some(droplet.id));

    db.store.remove_machine(droplet.id, NOW).await.expect("remove");
    assert_eq!(db.store.pool(db.team, cloud.uuid).await.expect("pool").hub_machine_id, None, "removal clears hub");
}

#[laravel::test(app = common::memory_app)]
async fn a_picked_network_must_not_overlap() {
    let db = memory().await;
    let net = |s: &str| PoolNetwork::Exactly(s.parse().expect("cidr"));
    let mut a = new_pool(db.team, "a");
    a.network = net("192.168.50.0/24");
    assert_eq!(db.store.create_pool(a, NOW).await.expect("a").mesh_cidr.to_string(), "192.168.50.0/24");

    let mut b = new_pool(db.team, "b");
    b.network = net("192.168.50.128/25");
    assert!(matches!(db.store.create_pool(b, NOW).await, Err(StoreError::Taken("mesh_cidr"))));

    let mut c = new_pool(new_team(&db.pool).await, "c");
    c.network = net("192.168.50.0/24");
    db.store.create_pool(c, NOW).await.expect("another team may use it");
}

#[laravel::test(app = common::memory_app)]
async fn find_pool_ignores_deleted() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    assert!(db.store.find_pool(p.uuid).await.expect("find").is_some());
    db.store.delete_pool(p.id, NOW).await.expect("DELETE");
    assert!(db.store.find_pool(p.uuid).await.expect("find").is_none());
}
