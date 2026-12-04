//! Activity store against the real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool, new_team};
use domain::{
    activity::{Activity, Actor, NewActivity},
    ids::JoinTokenUuid,
    store::{ActivityStore, MachineStore, PoolStore},
    time::Timestamp,
};

#[laravel::test(app = common::memory_app)]
async fn records_and_pages_newest_first() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");

    let token = JoinTokenUuid::new();
    let events = [
        (Actor::User(db.user), None, Activity::PoolCreated),
        (Actor::Agent(m.id), None, Activity::MachineJoined { token }),
        (Actor::System, Some(m.id), Activity::MachineOffline { last_handshake_at: Some(NOW) }),
    ];
    for (i, (actor, machine_id, activity)) in events.iter().cloned().enumerate() {
        let new = NewActivity {
            team_id: db.team,
            pool_id: Some(p.id),
            machine_id,
            actor,
            activity,
            ip: Some("10.0.0.1".parse().expect("ip")),
        };
        db.store.record(new, Timestamp(NOW.0 + i64::try_from(i).expect("small"))).await.expect("record");
    }

    let page = db.store.activity(db.team, None, 2).await.expect("page 1");
    assert_eq!(page.len(), 2);
    assert!(matches!(page[0].activity, Activity::MachineOffline { .. }));
    assert_eq!(page[1].activity, Activity::MachineJoined { token });
    assert_eq!(page[1].actor, Actor::Agent(m.id));
    assert_eq!(page[1].machine_id, Some(m.id), "agent events are on the agent's machine");

    let rest = db.store.activity(db.team, Some(page[1].id), 10).await.expect("page 2");
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].actor, Actor::User(db.user));

    let other = new_team(&db.pool).await;
    assert!(db.store.activity(other, None, 10).await.expect("other").is_empty());
}

#[laravel::test(app = common::memory_app)]
async fn the_table_rejects_inconsistent_actors() {
    let db = memory().await;
    // A user actor without a user: the CHECK refuses it even if code slips.
    let bad = store::run!(&db.pool, |p| {
        sqlx::query(
            "INSERT INTO activity_events (uuid, team_id, actor_kind, action, created_at) \
             VALUES ($1, $2, 'user', 'pool.created', $3)",
        )
        .bind(domain::ids::StoredUuid::new())
        .bind(db.team)
        .bind(domain::time::Stamp(NOW))
        .execute(p)
        .await
        .map(drop)
    });
    assert!(bad.is_err());
}
