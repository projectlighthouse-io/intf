//! Passkeys up to the browser: ceremony options, refusals, sudo mode, listing.
//! The WebAuthn ceremony itself needs an authenticator; it's checked in a browser (floor 7).

mod common;

use common::{PASSWORD, TestApp};
use route::http::StatusCode;
use serde_json::json;

/// A well-formed `PublicKeyCredential` JSON for a credential nobody registered.
fn unknown_credential() -> serde_json::Value {
    json!({
        "id": "AAAA", "rawId": "AAAA", "type": "public-key", "extensions": {},
        "response": { "authenticatorData": "AAAA", "clientDataJSON": "AAAA", "signature": "AAAA", "userHandle": null }
    })
}

#[tokio::test]
async fn passwordless_options_carry_a_challenge_for_this_site() {
    let t = TestApp::new().await;
    let res = t.post_json("/login/passkey/options", json!({})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let options = res.json();
    assert!(options["publicKey"]["challenge"].as_str().is_some_and(|c| c.len() > 16), "{options}");
    assert_eq!(options["publicKey"]["rpId"], "localhost");
}

#[tokio::test]
async fn an_unknown_passkey_is_refused() {
    let t = TestApp::new().await;
    t.post_json("/login/passkey/options", json!({})).await;
    let res = t.post_json("/login/passkey", json!({ "credential": unknown_credential() })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text());
    assert!(res.json()["errors"]["passkey"].is_array());
}

#[tokio::test]
async fn adding_a_passkey_needs_sudo_mode() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.post_json("/account/passkeys/options", json!({})).await;
    assert_eq!(res.status.as_u16(), 423, "not confirmed yet: {}", res.text());

    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    let res = t.post_json("/account/passkeys/options", json!({})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let user = &res.json()["publicKey"]["user"];
    assert_eq!(user["name"], "sam@example.com");
    assert_eq!(user["displayName"], "Sam");
}

#[tokio::test]
async fn account_lists_passkeys_and_unknown_ones_are_404() {
    let t = TestApp::new().await;
    t.register_sam().await;
    assert_eq!(t.visit("/account").await.json()["props"]["passkeys"], json!([]));
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    let res = t.request("DELETE", &format!("/account/passkeys/{}", uuid::Uuid::now_v7()), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn second_factor_options_need_a_pending_sign_in() {
    let t = TestApp::new().await;
    let res = t.post_json("/two-factor/passkey/options", json!({})).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
}
