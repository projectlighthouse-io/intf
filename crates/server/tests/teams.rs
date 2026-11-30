//! Teams: no personal team; create one, pick one, switch.

mod common;

use common::{PASSWORD, TestApp};
use route::http::StatusCode;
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
