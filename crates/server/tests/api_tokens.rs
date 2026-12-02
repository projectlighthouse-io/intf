//! API tokens on the account page: made once, listed, revoked.

mod common;

use common::{PASSWORD, TestApp};
use laravel::axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn make_list_and_revoke_a_token() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let new = json!({ "name": "cli-macbook", "scopes": ["machines:write", "machines:read", "machines:read"], "expires_in_days": 90 });

    let res = t.post_json("/account/tokens", new.clone()).await;
    assert_eq!(res.status.as_u16(), 423, "sudo mode first");
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    t.post("/account/tokens", new).await;

    let page = t.visit("/account").await.json();
    let created = &page["props"]["created_token"];
    let secret = created["secret"].as_str().expect("secret shown once").to_owned();
    assert!(secret.starts_with("intf_") && secret.len() > 40, "{secret}");
    let token = &page["props"]["api_tokens"][0];
    assert_eq!(token["name"], "cli-macbook");
    assert_eq!(token["scopes"], json!(["machines:read", "machines:write"]));
    assert!(token["expires_at"].is_string());
    assert!(t.visit("/account").await.json()["props"]["created_token"].is_null(), "only once");

    // Only the hash of what the person will send is stored.
    let hashes: Vec<String> =
        store::run!(&t.app.pool, |p| sqlx::query_scalar("SELECT token_hash FROM api_tokens").fetch_all(p).await)
            .expect("rows");
    assert_eq!(hashes, [server::users::hash_token(&secret)]);

    let uuid = token["uuid"].as_str().expect("uuid").to_owned();
    let res = t.request("DELETE", &format!("/account/tokens/{uuid}"), None).await;
    assert!(res.status.is_redirection());
    assert_eq!(t.visit("/account").await.json()["props"]["api_tokens"], json!([]));
    assert_eq!(t.request("DELETE", &format!("/account/tokens/{uuid}"), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn scopes_are_checked() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    // Not a scope at all: the body doesn't parse.
    let res = t.post_json("/account/tokens", json!({ "name": "x", "scopes": ["root"] })).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let res = t.post_json("/account/tokens", json!({ "name": "x", "scopes": [] })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}
