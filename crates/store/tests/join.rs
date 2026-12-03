//! Join token and attempt stores against the real schema.

mod common;

use common::{NOW, file, memory, new_pool, slug};
use domain::{
    ids::{JoinTokenUuid, PoolId, UserId},
    join::{JoinError, JoinErrorCode, JoinErrorKind, JoinStep, JoinTokenKind, NewJoinToken, StepStatus},
    store::{JoinAttemptStore, JoinTokenStore, MachineStore, PoolStore, StoreError},
    time::Timestamp,
    types::{Secs, TokenHash, TokenPrefix},
};

fn token(pool: PoolId, user: UserId, kind: JoinTokenKind, max_uses: i64, seed: u8) -> NewJoinToken {
    NewJoinToken {
        pool_id: pool,
        name: "pi-4 one-off".into(),
        prefix: TokenPrefix("join_r8Vn".into()),
        token_hash: TokenHash(vec![seed; 32]),
        kind,
        max_uses,
        default_labels: vec![slug("home")],
        expires_at: Timestamp(NOW.0 + 3600),
        created_by: user,
    }
}

fn code(r: Result<domain::join::JoinToken, JoinErrorKind>) -> Option<JoinErrorCode> {
    r.err().map(|k| k.code())
}

#[laravel::test(app = common::memory_app)]
async fn single_use_token_works_once() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 99, 1), NOW).await.expect("t");
    assert_eq!(t.max_uses, 1, "single-use ignores max_uses");
    assert_eq!(t.default_labels.0, [slug("home")]);

    let used = db.store.use_join_token(&t.token_hash, NOW).await.expect("db").expect("first use");
    assert_eq!(used.use_count, 1);
    assert_eq!(code(db.store.use_join_token(&t.token_hash, NOW).await.expect("db")), Some(JoinErrorCode::TokenUsedUp));
}

#[laravel::test(app = common::memory_app)]
async fn refusals_say_why() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::Reusable, 5, 1), NOW).await.expect("t");

    let unknown = TokenHash(vec![9; 32]);
    assert_eq!(code(db.store.use_join_token(&unknown, NOW).await.expect("db")), Some(JoinErrorCode::TokenInvalid));

    let after_expiry = Timestamp(NOW.0 + 3600);
    assert_eq!(
        code(db.store.use_join_token(&t.token_hash, after_expiry).await.expect("db")),
        Some(JoinErrorCode::TokenExpired)
    );

    db.store.revoke_join_token(p.id, t.uuid, NOW).await.expect("revoke");
    db.store.revoke_join_token(p.id, t.uuid, Timestamp(NOW.0 + 9)).await.expect("revoke again");
    let refused = db.store.use_join_token(&t.token_hash, NOW).await.expect("db");
    assert_eq!(refused.err(), Some(JoinErrorKind::TokenRevoked { revoked_at: NOW }), "first revoke time kept");
}

#[laravel::test(app = common::memory_app)]
async fn deleted_pool_token_is_invalid() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::Reusable, 5, 1), NOW).await.expect("t");
    db.store.delete_pool(p.id, NOW).await.expect("DELETE");
    assert_eq!(code(db.store.use_join_token(&t.token_hash, NOW).await.expect("db")), Some(JoinErrorCode::TokenInvalid));
}

#[laravel::test(app = common::memory_app)]
async fn revoke_is_scoped_to_the_pool() {
    let db = memory().await;
    let home = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("home");
    let cloud = db.store.create_pool(new_pool(db.team, "cloud"), NOW).await.expect("cloud");
    let t = db.store.create_join_token(token(home.id, db.user, JoinTokenKind::SingleUse, 1, 1), NOW).await.expect("t");
    assert!(matches!(db.store.revoke_join_token(cloud.id, t.uuid, NOW).await, Err(StoreError::NotFound)));
    assert!(matches!(db.store.revoke_join_token(home.id, JoinTokenUuid::new(), NOW).await, Err(StoreError::NotFound)));
}

#[laravel::test(app = common::memory_app)]
async fn listing_is_newest_first() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let a = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 1, 1), NOW).await.expect("a");
    let b = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 1, 2), NOW).await.expect("b");
    let list = db.store.join_tokens(p.id).await.expect("list");
    assert_eq!(list.iter().map(|t| t.id).collect::<Vec<_>>(), [b.id, a.id]);
}

#[laravel::test(app = common::file_app)]
async fn racing_agents_share_a_single_use_token_once() {
    let db = file("token-race").await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 1, 1), NOW).await.expect("t");
    let tasks: Vec<_> = (0..16)
        .map(|_| {
            let (store, hash) = (db.store.clone(), t.token_hash.clone());
            laravel::task::spawn(async move { store.use_join_token(&hash, NOW).await })
        })
        .collect();
    let mut wins = 0;
    for task in tasks {
        if task.await.expect("task").expect("db").is_ok() {
            wins += 1;
        }
    }
    assert_eq!(wins, 1);
}

#[laravel::test(app = common::memory_app)]
async fn attempts_track_steps_and_errors() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 1, 1), NOW).await.expect("t");
    let a = db.store.start_attempt(t.id, Some("81.2.3.4".parse().expect("ip")), NOW).await.expect("attempt");
    assert_eq!(a.steps.0.len(), 5);
    assert!(a.last_error.is_none());

    let m = db.store.add_machine(common::new_machine(p.id, "pi", 1), NOW).await.expect("machine");
    let mut steps = a.steps.0.clone();
    steps[0].status = StepStatus::Done;
    steps[1].status = StepStatus::Failed;
    let error = JoinError { step: JoinStep::Keys, at: NOW, kind: JoinErrorKind::TimedOut { after: Secs(30) } };
    // Failing is a claim: the first caller wins, a second (another instance) gets false.
    let b = db.store.start_attempt(t.id, None, NOW).await.expect("another attempt");
    assert!(db.store.fail_attempt(b.id, &steps, &error).await.expect("fail"));
    assert!(!db.store.fail_attempt(b.id, &steps, &error).await.expect("again"), "already failed");
    db.store.update_attempt(a.id, Some(m.id), &steps, Some(&error)).await.expect("UPDATE");
    // A later update without a machine keeps the one already set.
    db.store.update_attempt(a.id, None, &steps, Some(&error)).await.expect("UPDATE again");

    // As text on both databases (Postgres keeps JSONB; its text form adds spaces).
    let (machine_id, steps_json, error_json): (Option<i64>, String, String) = store::run!(&db.pool, |p| {
        sqlx::query_as(
            "SELECT machine_id, CAST(steps AS TEXT), CAST(last_error AS TEXT) FROM join_attempts WHERE id = $1",
        )
        .bind(a.id)
        .fetch_one(p)
        .await
    })
    .expect("row");
    let (steps_json, error_json) = (steps_json.replace(' ', ""), error_json.replace(' ', ""));
    assert_eq!(machine_id, Some(m.id.0));
    assert!(steps_json.contains(r#""status":"failed""#));
    assert!(error_json.contains(r#""code":"timed_out""#));

    let used = db.store.token_machines(p.id).await.expect("used by");
    assert_eq!(used.len(), 1);
    assert_eq!((used[0].0, used[0].1, used[0].3), (t.id, m.uuid, NOW));
}

#[laravel::test(app = common::memory_app)]
async fn find_without_spending_and_stalled_attempts() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let t = db.store.create_join_token(token(p.id, db.user, JoinTokenKind::SingleUse, 1, 1), NOW).await.expect("t");
    let found = db.store.find_join_token(&t.token_hash).await.expect("db").expect("found");
    assert_eq!(found.use_count, 0, "not spent");
    assert!(db.store.find_join_token(&TokenHash(vec![9; 32])).await.expect("db").is_none());

    let m = db.store.add_machine(common::new_machine(p.id, "pi", 1), NOW).await.expect("machine");
    let a = db.store.start_attempt(t.id, None, NOW).await.expect("attempt");
    let mut steps = a.steps.0.clone();
    for s in &mut steps[..4] {
        s.status = StepStatus::Done;
    }
    steps[4].status = StepStatus::Running;
    db.store.update_attempt(a.id, Some(m.id), &steps, None).await.expect("UPDATE");

    assert_eq!(db.store.latest_attempt(m.id).await.expect("db").map(|x| x.id), Some(a.id));
    assert!(db.store.stalled_attempts(NOW).await.expect("db").is_empty(), "not before the cutoff");
    let stalled = db.store.stalled_attempts(Timestamp(NOW.0 + 1)).await.expect("db");
    assert_eq!(stalled.iter().map(|x| x.id).collect::<Vec<_>>(), [a.id]);
}
