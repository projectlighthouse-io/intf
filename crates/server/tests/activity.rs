//! Account actions land in the current team's activity log.

mod common;

use common::{PASSWORD, TestApp};
use domain::{
    activity::{Activity, Actor, SignInMethod},
    ids::TeamId,
    store::ActivityStore,
};
use serde_json::json;

async fn log(t: &TestApp) -> Vec<Activity> {
    let team: i64 =
        store::run!(&t.app.pool, |p| sqlx::query_scalar("SELECT id FROM teams").fetch_one(p).await).expect("team");
    let events = t.app.store.activity(TeamId(team), None, 50).await.expect("activity");
    assert!(events.iter().all(|e| matches!(e.actor, Actor::User(_)) && e.ip.is_some()), "by a user, with the IP");
    events.into_iter().rev().map(|e| e.activity).collect()
}

#[tokio::test]
async fn account_actions_are_logged_once_there_is_a_team() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    // No team yet: nothing to log into.
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;

    t.post("/teams", json!({ "name": "Sam's lab" })).await;
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    let new = "an even longer passphrase";
    t.post("/account/password", json!({ "current_password": PASSWORD, "password": new, "password_confirmation": new }))
        .await;

    assert_eq!(
        log(&t).await,
        [
            Activity::TeamCreated,
            Activity::SignedOut,
            // The first browser someone signs in from isn't "new".
            Activity::SignedIn {
                method: SignInMethod::Password,
                device: Some("Unknown browser".into()),
                new_device: false
            },
            Activity::PasswordChanged
        ]
    );
}
