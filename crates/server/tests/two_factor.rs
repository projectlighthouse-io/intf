//! Two-factor: turning it on, the sign-in challenge, backup codes, trusted browsers.

mod common;

use common::{PASSWORD, TestApp};
use route::http::StatusCode;
use serde_json::json;
use server::rate_limit::{Feature, KeySpec, Per, RateLimit};
use totp_rs::{Algorithm, Secret, TOTP};

/// The code for `offset` 30-second steps from now. Each step works once, so tests that
/// need several codes take different steps (the server accepts one either side).
fn code(secret: &str, offset: i64) -> String {
    let bytes = Secret::Encoded(secret.to_owned()).to_bytes().expect("base32 secret");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let at = now.saturating_add_signed(offset * 30);
    TOTP::new_unchecked(Algorithm::SHA1, 6, 1, 30, bytes).generate(at)
}

/// Sam with two-factor on. Returns the secret and the backup codes.
async fn sam_with_two_factor(t: &TestApp) -> (String, Vec<String>) {
    t.register_sam().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD }))
        .await;
    t.post("/account/two-factor", json!({})).await;
    let page = t.visit("/account/two-factor").await.json();
    assert_eq!(page["component"], "account/two-factor");
    assert_eq!(page["props"]["status"]["confirming"], true);
    let secret = page["props"]["setup"]["secret"].as_str().expect("secret").to_owned();
    assert!(
        page["props"]["setup"]["qr_svg"]
            .as_str()
            .is_some_and(|s| s.contains("<svg"))
    );

    let res = t
        .post_json("/account/two-factor/confirm", json!({ "code": "000000" }))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "wrong first code");
    t.post("/account/two-factor/confirm", json!({ "code": code(&secret, -1) }))
        .await;
    let page = t.visit("/account/two-factor").await.json();
    assert_eq!(page["props"]["status"]["enabled"], true);
    let codes: Vec<String> = serde_json::from_value(page["props"]["backup_codes"].clone()).expect("backup codes once");
    assert!(
        t.visit("/account/two-factor").await.json()["props"]["backup_codes"].is_null(),
        "shown once"
    );
    (secret, codes)
}

async fn password_step(t: &TestApp) {
    t.post("/logout", json!({})).await;
    let res = t
        .post("/login", json!({ "email": "sam@example.com", "password": PASSWORD }))
        .await;
    assert_eq!(res.location(), Some("/two-factor"), "{}", res.text());
}

#[tokio::test]
async fn turning_on_needs_sudo_mode() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.request("POST", "/account/two-factor", Some(json!({}))).await;
    assert_ne!(
        res.headers.get("location").and_then(|v| v.to_str().ok()),
        Some("/account/two-factor")
    );
    assert_eq!(
        t.visit("/account/two-factor").await.json()["props"]["status"]["confirming"],
        false
    );
}

#[tokio::test]
async fn sign_in_needs_the_code() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;

    assert_eq!(
        t.visit("/account").await.location(),
        Some("/login"),
        "not signed in after the password alone"
    );
    assert_eq!(t.visit("/two-factor").await.json()["props"]["trust_days"], 30);

    let res = t.post_json("/two-factor/challenge", json!({ "code": "123456" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = t
        .post("/two-factor/challenge", json!({ "code": code(&secret, 0) }))
        .await;
    assert!(res.status.is_redirection(), "{}", res.text());
    assert_eq!(t.visit("/account").await.json()["props"]["two_factor"]["enabled"], true);
}

#[tokio::test]
async fn a_backup_code_works_once() {
    let t = TestApp::new().await;
    let (_, codes) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    t.post("/two-factor/challenge", json!({ "backup_code": codes[0] }))
        .await;
    let account = t.visit("/account").await.json();
    assert_eq!(account["props"]["two_factor"]["backup_codes_left"], codes.len() - 1);

    password_step(&t).await;
    let res = t
        .post_json("/two-factor/challenge", json!({ "backup_code": codes[0] }))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "used up");
}

#[tokio::test]
async fn trusted_browser_skips_the_challenge() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    t.post(
        "/two-factor/challenge",
        json!({ "code": code(&secret, 0), "trust_browser": true }),
    )
    .await;

    t.post("/logout", json!({})).await;
    let res = t
        .post("/login", json!({ "email": "sam@example.com", "password": PASSWORD }))
        .await;
    assert_ne!(res.location(), Some("/two-factor"), "trusted");

    // Another browser still gets the challenge.
    t.new_browser();
    password_step(&t).await;
}

#[tokio::test]
async fn wrong_codes_are_throttled_from_config() {
    let t = TestApp::with(|c| {
        c.rate_limits.insert(
            Feature::TwoFactor,
            RateLimit {
                per: Per::Minute,
                max: 2,
                by: KeySpec::try_from("user+ip".to_owned()).expect("spec"),
            },
        );
    })
    .await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    for _ in 0..2 {
        t.post_json("/two-factor/challenge", json!({ "code": "000000" })).await;
    }
    let res = t
        .post_json("/two-factor/challenge", json!({ "code": code(&secret, 1) }))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.text().contains("Too many"), "{}", res.text());
}
