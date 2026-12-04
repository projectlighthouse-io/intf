//! Join tokens: shown once, hashed, single-use or reusable, revocable.

mod common;

use common::TestApp;
use domain::{
    ids::PoolUuid,
    store::{JoinTokenStore, PoolStore},
    time::Timestamp,
};
use laravel::axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn make_use_and_revoke_tokens() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let base = format!("/pools/{uuid}");

    let res = t
        .post(
            &format!("{base}/tokens"),
            json!({ "name": "pi-4 one-off", "max_uses": "1", "expires_in_s": 900, "labels": ["home"] }),
        )
        .await;
    assert_eq!(res.location().map(str::to_owned), Some(format!("{base}/settings/tokens")));
    let page = t.visit(&format!("{base}/settings/tokens")).await.json();
    let secret = page["props"]["created"]["secret"].as_str().expect("secret once").to_owned();
    let row = &page["props"]["tokens"][0];
    assert!(secret.starts_with(row["prefix"].as_str().expect("prefix")));
    assert_eq!(
        (row["state"].as_str(), row["max_uses"].as_i64(), row["labels"].clone()),
        (Some("active"), Some(1), json!(["home"]))
    );
    assert!(t.visit(&format!("{base}/settings/tokens")).await.json()["props"]["created"].is_null(), "only once");

    // The secret works exactly once, through the store an agent's join will use.
    let hash = server::secrets::hash(&secret);
    assert!(
        t.laravel.scope(async || t.app.store.use_join_token(&hash, Timestamp::now()).await).await.expect("db").is_ok()
    );
    assert!(
        t.laravel.scope(async || t.app.store.use_join_token(&hash, Timestamp::now()).await).await.expect("db").is_err()
    );
    assert_eq!(t.visit(&format!("{base}/settings/tokens")).await.json()["props"]["tokens"][0]["state"], "used");

    t.post(&format!("{base}/tokens"), json!({ "name": "bulk", "max_uses": "5", "expires_in_s": 86400 })).await;
    let page = t.visit(&format!("{base}/settings/tokens")).await.json();
    let bulk = page["props"]["tokens"][0].clone();
    assert_eq!(bulk["max_uses"], 5);
    let res = t.request("DELETE", &format!("{base}/tokens/{}", bulk["uuid"].as_str().expect("uuid")), None).await;
    assert!(res.status.is_redirection(), "{} {}", res.status, res.text());
    assert_eq!(t.visit(&format!("{base}/settings/tokens")).await.json()["props"]["tokens"][0]["state"], "revoked");
    let res = t.request("DELETE", &format!("{base}/tokens/{}", uuid::Uuid::now_v7()), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    let pool = t
        .laravel
        .scope(async || t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await)
        .await
        .expect("db")
        .expect("pool");
    assert_eq!(t.laravel.scope(async || t.app.store.join_tokens(pool.id).await).await.expect("tokens").len(), 2);
}

#[tokio::test]
async fn token_form_is_checked() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let path = format!("/pools/{uuid}/tokens");
    for (body, field) in [
        (json!({ "name": "x", "max_uses": "0", "expires_in_s": 900 }), "max_uses"),
        (json!({ "name": "x", "max_uses": "1", "expires_in_s": 60 }), "expires_in_s"),
        (json!({ "name": "x", "max_uses": "1", "expires_in_s": 900, "labels": ["Not OK"] }), "labels"),
        (json!({ "name": "", "max_uses": "1", "expires_in_s": 900 }), "name"),
    ] {
        let res = t.post_json(&path, body).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        assert!(res.json()["errors"][field].is_array(), "{field}: {}", res.text());
    }
}
