//! Agent rollouts against the real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    rollouts::RolloutStatus,
    store::{MachineStore, PoolStore, RolloutStore},
    time::Timestamp,
};

#[laravel::test(app = common::memory_app)]
async fn steps_move_once_and_a_stop_fails_the_rest() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("a");
    let b = db.store.add_machine(new_machine(p.id, "b", 2), NOW).await.expect("b");
    let hub = db.store.add_machine(new_machine(p.id, "hub", 3), NOW).await.expect("hub");
    assert_eq!(db.store.start_rollout("0.2.0", &[a.id, b.id, hub.id], db.user, NOW).await.expect("start"), 3);
    assert_eq!(db.store.start_rollout("0.2.0", &[a.id], db.user, NOW).await.expect("again"), 0, "already in it");

    let steps = db.store.active_rollout_steps().await.expect("active");
    assert_eq!(steps.iter().map(|s| s.machine_id).collect::<Vec<_>>(), [a.id, b.id, hub.id], "in order, hub last");
    let later = Timestamp(NOW.0 + 5);
    assert!(
        db.store
            .move_rollout_step("0.2.0", a.id, RolloutStatus::Pending, RolloutStatus::Updating, None, later)
            .await
            .expect("move")
    );
    assert!(
        !db.store
            .move_rollout_step("0.2.0", a.id, RolloutStatus::Pending, RolloutStatus::Updating, None, later)
            .await
            .expect("move"),
        "once"
    );
    assert!(
        db.store
            .move_rollout_step(
                "0.2.0",
                a.id,
                RolloutStatus::Updating,
                RolloutStatus::RolledBack,
                Some("didn't come back"),
                later
            )
            .await
            .expect("move")
    );
    assert_eq!(db.store.stop_rollout("0.2.0", "stopped after a", later).await.expect("stop"), 2);
    assert!(db.store.active_rollout_steps().await.expect("active").is_empty(), "nothing left to do");
    let steps = db.store.rollout_steps(p.id, "0.2.0").await.expect("steps");
    assert_eq!(steps[0].status, RolloutStatus::RolledBack);
    assert_eq!((steps[0].started_at, steps[0].finished_at), (Some(later), Some(later)));
    assert_eq!((steps[2].status, steps[2].error.as_deref()), (RolloutStatus::Failed, Some("stopped after a")));
}
