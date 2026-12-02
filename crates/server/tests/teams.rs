//! Teams: no personal team; create one, pick one, switch.

mod common;

use common::{PASSWORD, TestApp};
use laravel::axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn a_new_account_has_no_team_and_is_asked_to_create_one() {
    let t = TestApp::new().await;
    t.register_sam().await;
    assert_eq!(t.visit("/").await.location(), Some("/teams/select"));
    assert_eq!(t.visit("/teams/select").await.location(), Some("/teams/create"), "no teams to pick from");
    assert_eq!(t.visit("/teams/create").await.json()["component"], "teams/create");

    let res = t.post("/teams", json!({ "name": "Sam's lab" })).await;
    assert_eq!(res.location(), Some("/"));
    assert_eq!(t.visit("/").await.location(), Some("/pools/create"), "a current team now, without pools");

    let range: String =
        store::run!(&t.app.pool, |p| sqlx::query_scalar("SELECT mesh_range FROM teams").fetch_one(p).await)
            .expect("team");
    assert_eq!(range, "10.80.0.0/16");
}

#[tokio::test]
async fn pick_and_switch_teams() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/teams", json!({ "name": "Home" })).await;
    t.post("/teams", json!({ "name": "Work" })).await;

    let page = t.visit("/teams/select").await.json();
    let teams = page["props"]["teams"].as_array().expect("teams").clone();
    assert_eq!(teams.len(), 2);
    let home = teams.iter().find(|t| t["name"] == "Home").expect("home");
    assert_eq!(home["role"], "owner");
    assert_eq!(home["current"], false, "the newest team is current");

    let uuid = home["uuid"].as_str().expect("uuid");
    t.post(&format!("/teams/{uuid}/switch"), json!({})).await;
    let page = t.visit("/teams/select").await.json();
    let home = page["props"]["teams"].as_array().expect("teams").iter().find(|t| t["name"] == "Home").cloned();
    assert_eq!(home.map(|h| h["current"].clone()), Some(json!(true)));
}

#[tokio::test]
async fn another_users_team_is_not_found() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.register_sam().await;
    t.post("/teams", json!({ "name": "Sam's lab" })).await;
    let sams = t.visit("/teams/select").await.json()["props"]["teams"][0]["uuid"].as_str().expect("uuid").to_owned();

    t.new_browser();
    t.post("/register", json!({ "name": "Eve", "email": "eve@example.com", "password": PASSWORD, "terms": true }))
        .await;
    let res = t.request("POST", &format!("/teams/{sams}/switch"), Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn team_name_is_required() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.post_json("/teams", json!({ "name": " " })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

// Behaviour the toolkit `teams` crate gives intf today, pinned over HTTP before teams move
// onto Laravel's auth (memberships are set up as rows, which survive the move).

/// The uuid of `name` on the team picker.
async fn team_uuid(t: &TestApp, name: &str) -> String {
    let page = t.visit("/teams/select").await.json();
    let teams = page["props"]["teams"].as_array().expect("teams").clone();
    teams.iter().find(|x| x["name"] == name).and_then(|x| x["uuid"].as_str()).expect("team").to_owned()
}

/// Sam owns "Sam's lab"; Eve signed up and is signed in, with no team of her own.
async fn sam_and_eve() -> TestApp {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.sam_with_team().await;
    t.register_eve().await;
    t
}

#[tokio::test]
async fn a_member_without_a_pick_is_sent_to_the_picker() {
    let t = sam_and_eve().await;
    t.add_member("eve@example.com", "Sam's lab", "member").await;

    assert_eq!(t.visit("/pools/create").await.location(), Some("/teams/select"));
    assert_eq!(t.visit("/").await.location(), Some("/teams/select"), "no fallback to her first team");
    let page = t.visit("/teams/select").await.json();
    assert_eq!(page["props"]["teams"][0]["name"], "Sam's lab");
    assert_eq!(page["props"]["teams"][0]["role"], "member");
    assert_eq!(page["props"]["teams"][0]["current"], false);
    assert!(page["props"]["team"].is_null(), "no current team in the shared props");
}

#[tokio::test]
async fn no_team_at_all_is_sent_to_create_one() {
    let t = TestApp::new().await;
    t.register_sam().await;
    assert_eq!(t.visit("/pools/create").await.location(), Some("/teams/create"));
    assert_eq!(t.post("/pools", json!({ "name": "home" })).await.location(), Some("/teams/create"));
}

#[tokio::test]
async fn api_clients_without_a_team_get_409() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.get("/pools/create").await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json(), json!({ "error": "team_required" }));
    let res = t.post_json("/pools", json!({ "name": "home" })).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json(), json!({ "error": "team_required" }));
}

#[tokio::test]
async fn picking_a_team_returns_to_the_page_that_asked_once() {
    let t = sam_and_eve().await;
    t.add_member("eve@example.com", "Sam's lab", "member").await;
    assert_eq!(t.visit("/pools/create?from=x").await.location(), Some("/teams/select"));
    let sams = team_uuid(&t, "Sam's lab").await;
    assert_eq!(t.post(&format!("/teams/{sams}/switch"), json!({})).await.location(), Some("/pools/create?from=x"));
    assert_eq!(t.post(&format!("/teams/{sams}/switch"), json!({})).await.location(), Some("/"), "used once");

    // Creating the first team returns there too.
    let t = TestApp::new().await;
    t.register_sam().await;
    assert_eq!(t.visit("/pools/create").await.location(), Some("/teams/create"));
    assert_eq!(t.post("/teams", json!({ "name": "Lab" })).await.location(), Some("/pools/create"));
}

#[tokio::test]
async fn the_pick_is_remembered_for_the_next_sign_in() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/teams", json!({ "name": "Home" })).await;
    t.post("/teams", json!({ "name": "Work" })).await;
    let home = team_uuid(&t, "Home").await;
    t.post(&format!("/teams/{home}/switch"), json!({})).await;

    t.new_browser();
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(t.visit("/account").await.json()["props"]["team"]["name"], "Home");
    let sam = t.user_id("sam@example.com").await;
    let current: Option<i64> = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT current_team_id FROM users WHERE id = $1").bind(sam).fetch_one(p).await
    })
    .expect("user");
    let home_id: i64 = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT id FROM teams WHERE name = 'Home'").fetch_one(p).await
    })
    .expect("team");
    assert_eq!(current, Some(home_id));
}

#[tokio::test]
async fn losing_access_clears_the_pick() {
    let t = sam_and_eve().await;
    t.add_member("eve@example.com", "Sam's lab", "member").await;
    let sams = team_uuid(&t, "Sam's lab").await;
    t.post(&format!("/teams/{sams}/switch"), json!({})).await;
    assert_eq!(t.visit("/account").await.json()["props"]["team"]["name"], "Sam's lab");

    t.remove_memberships("eve@example.com").await;
    assert_eq!(t.visit("/pools/create").await.location(), Some("/teams/create"), "no team left");
    assert!(t.visit("/account").await.json()["props"]["team"].is_null());
    assert_eq!(t.visit("/").await.location(), Some("/teams/select"));
    let eve = t.user_id("eve@example.com").await;
    let current: Option<i64> = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT current_team_id FROM users WHERE id = $1").bind(eve).fetch_one(p).await
    })
    .expect("user");
    assert_eq!(current, None);
}

#[tokio::test]
async fn switching_to_a_team_you_cant_open_changes_nothing() {
    let t = sam_and_eve().await;
    let sams = {
        // Sam's uuid, read as Sam would see it: from the rows.
        let uuid: Vec<u8> = store::run!(&t.app.pool, |p| {
            sqlx::query_scalar("SELECT uuid FROM teams WHERE name = 'Sam''s lab'").fetch_one(p).await
        })
        .unwrap_or_default();
        uuid::Uuid::from_slice(&uuid).map(|u| u.to_string()).unwrap_or_default()
    };
    t.post("/teams", json!({ "name": "Eve's lab" })).await;
    if !sams.is_empty() {
        let res = t.request("POST", &format!("/teams/{sams}/switch"), Some(json!({}))).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(t.visit("/account").await.json()["props"]["team"]["name"], "Eve's lab");
    let internal: i64 = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT id FROM teams WHERE name = 'Sam''s lab'").fetch_one(p).await
    })
    .expect("team");
    for bad in [internal.to_string(), uuid::Uuid::now_v7().to_string(), "abc".to_owned()] {
        let res = t.request("POST", &format!("/teams/{bad}/switch"), Some(json!({}))).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}");
    }
}

#[tokio::test]
async fn team_names_may_repeat() {
    let t = sam_and_eve().await;
    assert!(t.post("/teams", json!({ "name": "Lab" })).await.status.is_redirection());
    t.new_browser();
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert!(t.post("/teams", json!({ "name": "Lab" })).await.status.is_redirection());
    assert!(t.post("/teams", json!({ "name": "Lab" })).await.status.is_redirection(), "twice for one person too");

    let page = t.visit("/teams/select").await.json();
    let teams = page["props"]["teams"].as_array().expect("teams").clone();
    let names: Vec<_> = teams.iter().map(|x| x["name"].as_str().unwrap_or_default().to_owned()).collect();
    assert_eq!(names, ["Sam's lab", "Lab", "Lab"], "in the order they were made");
    assert_ne!(teams[1]["uuid"], teams[2]["uuid"]);
    for team in &teams {
        let mut keys: Vec<_> = team.as_object().expect("object").keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["current", "name", "role", "uuid"], "uuids only, no internal ids");
    }
    let shared = t.visit("/account").await.json()["props"]["team"].clone();
    assert!(shared.get("id").is_none(), "{shared}");
}

#[tokio::test]
async fn admins_manage_pools_and_members_cannot_make_them() {
    let t = sam_and_eve().await;
    t.new_browser();
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;

    t.new_browser();
    t.post("/login", json!({ "email": "eve@example.com", "password": PASSWORD })).await;
    t.add_member("eve@example.com", "Sam's lab", "member").await;
    let sams = team_uuid(&t, "Sam's lab").await;
    t.post(&format!("/teams/{sams}/switch"), json!({})).await;
    assert_eq!(t.visit("/pools/create").await.status, StatusCode::OK, "the page has no role check");
    assert_eq!(t.request("POST", "/pools", Some(json!({ "name": "mine" }))).await.status, StatusCode::FORBIDDEN);

    t.remove_memberships("eve@example.com").await;
    t.add_member("eve@example.com", "Sam's lab", "admin").await;
    t.post(&format!("/teams/{sams}/switch"), json!({})).await;
    let page = t.visit(&format!("/pools/{uuid}")).await.json();
    assert_eq!(page["props"]["team"]["can_open_terminals"], true);
    assert!(t.request("DELETE", &format!("/pools/{uuid}"), None).await.status.is_redirection(), "admins manage");
}

#[tokio::test]
async fn signed_out_visitors_are_sent_to_sign_in() {
    let t = TestApp::new().await;
    for path in ["/pools/create", "/teams/select", "/teams/create"] {
        assert_eq!(t.visit(path).await.location(), Some("/login"), "{path}");
    }
    let res = t.request("POST", &format!("/teams/{}/switch", uuid::Uuid::now_v7()), Some(json!({}))).await;
    assert_eq!(res.location(), Some("/login"));
}
