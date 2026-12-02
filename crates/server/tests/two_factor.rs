//! Two-factor: turning it on, the sign-in challenge, backup codes, trusted browsers.

mod common;

use common::{PASSWORD, TestApp};
use laravel::axum::http::StatusCode;
use serde_json::json;
use server::rate_limit::{Feature, KeySpec, Per, RateLimit};
use totp_rs::{Algorithm, Secret, TOTP};

/// The code for `offset` 30-second steps from now. Each step works once, so tests that
/// need several codes take different steps (the server accepts one either side).
fn code(secret: &str, offset: i64) -> String {
    let bytes = Secret::Encoded(secret.to_owned()).to_bytes().expect("base32 secret");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_secs();
    let at = now.saturating_add_signed(offset * 30);
    TOTP::new_unchecked(Algorithm::SHA1, 6, 1, 30, bytes).generate(at)
}

/// Sam with two-factor on. Returns the secret and the backup codes.
async fn sam_with_two_factor(t: &TestApp) -> (String, Vec<String>) {
    t.register_sam().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    t.post("/account/two-factor", json!({})).await;
    let page = t.visit("/account/two-factor").await.json();
    assert_eq!(page["component"], "account/two-factor");
    assert_eq!(page["props"]["status"]["confirming"], true);
    let secret = page["props"]["setup"]["secret"].as_str().expect("secret").to_owned();
    assert!(page["props"]["setup"]["qr_svg"].as_str().is_some_and(|s| s.contains("<svg")));

    let res = t.post_json("/account/two-factor/confirm", json!({ "code": "000000" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "wrong first code");
    t.post("/account/two-factor/confirm", json!({ "code": code(&secret, -1) })).await;
    let page = t.visit("/account/two-factor").await.json();
    assert_eq!(page["props"]["status"]["enabled"], true);
    let codes: Vec<String> = serde_json::from_value(page["props"]["backup_codes"].clone()).expect("backup codes once");
    assert!(t.visit("/account/two-factor").await.json()["props"]["backup_codes"].is_null(), "shown once");
    (secret, codes)
}

async fn password_step(t: &TestApp) {
    t.post("/logout", json!({})).await;
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(res.location(), Some("/two-factor"), "{}", res.text());
}

#[tokio::test]
async fn turning_on_needs_sudo_mode() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.request("POST", "/account/two-factor", Some(json!({}))).await;
    assert_ne!(res.headers.get("location").and_then(|v| v.to_str().ok()), Some("/account/two-factor"));
    assert_eq!(t.visit("/account/two-factor").await.json()["props"]["status"]["confirming"], false);
}

#[tokio::test]
async fn sign_in_needs_the_code() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;

    assert_eq!(t.visit("/account").await.location(), Some("/login"), "not signed in after the password alone");
    assert_eq!(t.visit("/two-factor").await.json()["props"]["trust_days"], 30);

    let res = t.post_json("/two-factor/challenge", json!({ "code": "123456" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = t.post("/two-factor/challenge", json!({ "code": code(&secret, 0) })).await;
    assert!(res.status.is_redirection(), "{}", res.text());
    assert_eq!(t.visit("/account").await.json()["props"]["two_factor"]["enabled"], true);
}

#[tokio::test]
async fn a_backup_code_works_once() {
    let t = TestApp::new().await;
    let (_, codes) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    t.post("/two-factor/challenge", json!({ "backup_code": codes[0] })).await;
    let account = t.visit("/account").await.json();
    assert_eq!(account["props"]["two_factor"]["backup_codes_left"], codes.len() - 1);

    password_step(&t).await;
    let res = t.post_json("/two-factor/challenge", json!({ "backup_code": codes[0] })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "used up");
}

#[tokio::test]
async fn trusted_browser_skips_the_challenge() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    t.post("/two-factor/challenge", json!({ "code": code(&secret, 0), "trust_browser": true })).await;

    t.post("/logout", json!({})).await;
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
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
            RateLimit { per: Per::Minute, max: 2, by: KeySpec::try_from("user+ip".to_owned()).expect("spec") },
        );
    })
    .await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    for _ in 0..2 {
        t.post_json("/two-factor/challenge", json!({ "code": "000000" })).await;
    }
    let res = t.post_json("/two-factor/challenge", json!({ "code": code(&secret, 1) })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.text().contains("Too many"), "{}", res.text());
}

// Behaviour the toolkit `factor2` crate gives intf today, pinned over HTTP before 2FA is
// rebuilt on Laravel's auth (same tables, same stored formats).

fn set_cookie<'a>(res: &'a common::Res, name: &str) -> Option<&'a str> {
    res.headers
        .get_all(laravel::axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with(&format!("{name}=")))
}

#[tokio::test]
async fn setup_shows_a_standard_otpauth_uri_and_the_same_secret_until_confirmed() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    t.post("/account/two-factor", json!({})).await;
    let first = t.visit("/account/two-factor").await.json()["props"]["setup"].clone();
    let uri = first["uri"].as_str().expect("uri");
    assert!(uri.starts_with("otpauth://totp/intf:sam%40example%2Ecom?secret="), "{uri}");
    assert!(uri.ends_with("&issuer=intf&algorithm=SHA1&digits=6&period=30"), "{uri}");
    let again = t.visit("/account/two-factor").await.json()["props"]["setup"].clone();
    assert_eq!(again["secret"], first["secret"], "a reload shows the same secret");

    // Not confirmed: sign-in doesn't ask for a code yet.
    t.post("/logout", json!({})).await;
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_ne!(res.location(), Some("/two-factor"));
}

#[tokio::test]
async fn confirming_gives_ten_backup_codes_and_it_cant_be_turned_on_twice() {
    let t = TestApp::new().await;
    let (_, codes) = sam_with_two_factor(&t).await;
    assert_eq!(codes.len(), 10);
    for c in &codes {
        let (a, b) = c.split_once('-').expect("dash");
        let ok = |p: &str| p.len() == 10 && p.chars().all(|ch| "abcdefghijkmnpqrstuvwxyz23456789".contains(ch));
        assert!(ok(a) && ok(b), "{c}");
    }
    let res = t.post_json("/account/two-factor", json!({})).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "already on");
}

#[tokio::test]
async fn each_time_step_signs_in_once() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await; // confirmed with step -1
    password_step(&t).await;
    let res = t.post_json("/two-factor/challenge", json!({ "code": code(&secret, -1) })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "the confirming code's step is used up");

    let before = t.cookie("session");
    assert!(t.post("/two-factor/challenge", json!({ "code": code(&secret, 0) })).await.status.is_redirection());
    assert_ne!(t.cookie("session"), before, "a new session once signed in");
    assert_eq!(t.post("/two-factor/challenge", json!({ "code": code(&secret, 0) })).await.location(), Some("/"));

    password_step(&t).await;
    let res = t.post_json("/two-factor/challenge", json!({ "code": code(&secret, 0) })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "the same code twice");
    assert!(t.post("/two-factor/challenge", json!({ "code": code(&secret, 1) })).await.status.is_redirection());
}

#[tokio::test]
async fn nothing_pending_sends_you_to_sign_in() {
    let t = TestApp::new().await;
    assert_eq!(t.visit("/two-factor").await.location(), Some("/login"));
    assert_eq!(t.post("/two-factor/challenge", json!({ "code": "123456" })).await.location(), Some("/login"));
}

#[tokio::test]
async fn backup_codes_ignore_case_and_spacing() {
    let t = TestApp::new().await;
    let (_, codes) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    assert!(
        t.post("/two-factor/challenge", json!({ "backup_code": codes[0].to_uppercase() }))
            .await
            .status
            .is_redirection()
    );
    password_step(&t).await;
    let spaced = codes[1].replace('-', " ");
    assert!(t.post("/two-factor/challenge", json!({ "backup_code": spaced })).await.status.is_redirection());
}

#[tokio::test]
async fn trusted_browsers_are_listed_and_can_be_forgotten() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    let res = t.post("/two-factor/challenge", json!({ "code": code(&secret, 0), "trust_browser": true })).await;
    let cookie = set_cookie(&res, "two_factor_trusted").expect("trust cookie").to_owned();
    for part in ["Path=/", "Max-Age=2592000", "HttpOnly", "SameSite=Lax", "Secure"] {
        assert!(cookie.contains(part), "{part} in {cookie}");
    }
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await; // trusted: no code

    let devices = t.visit("/account/two-factor").await.json()["props"]["devices"].clone();
    let device = devices[0].clone();
    assert!(device["uuid"].is_string() && !device["last_used_at"].is_null(), "{device}");
    assert!(device.get("id").is_none() && device.get("user_id").is_none(), "{device}");

    let uuid = device["uuid"].as_str().expect("uuid");
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert!(t.request("DELETE", &format!("/account/two-factor/devices/{uuid}"), None).await.status.is_redirection());
    let other = uuid::Uuid::now_v7();
    let res = t.request("DELETE", &format!("/account/two-factor/devices/{other}"), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    password_step(&t).await; // asked again
}

#[tokio::test]
async fn a_forged_or_borrowed_trust_cookie_is_ignored() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    let (_, _) = sam_with_two_factor(&t).await;
    t.new_browser();
    t.set_cookie("two_factor_trusted", "forged");
    password_step(&t).await;

    // Eve's genuine trust cookie doesn't vouch for Sam.
    t.register_eve().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    t.post("/account/two-factor", json!({})).await;
    let secret =
        t.visit("/account/two-factor").await.json()["props"]["setup"]["secret"].as_str().expect("s").to_owned();
    t.post("/account/two-factor/confirm", json!({ "code": code(&secret, -1) })).await;
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "eve@example.com", "password": PASSWORD })).await;
    t.post("/two-factor/challenge", json!({ "code": code(&secret, 0), "trust_browser": true })).await;
    let eves = t.cookie("two_factor_trusted").expect("eve trusted");
    t.new_browser();
    t.set_cookie("two_factor_trusted", &eves);
    password_step(&t).await;
}

#[tokio::test]
async fn new_backup_codes_replace_the_old_ones() {
    let t = TestApp::new().await;
    let (_, old) = sam_with_two_factor(&t).await;
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    t.post("/two-factor/challenge", json!({ "backup_code": old[0] })).await;
    assert_eq!(t.request_json("POST", "/account/two-factor/backup-codes", json!({})).await.status.as_u16(), 423);
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    t.post("/account/two-factor/backup-codes", json!({})).await;
    let new: Vec<String> =
        serde_json::from_value(t.visit("/account/two-factor").await.json()["props"]["backup_codes"].clone())
            .expect("new");
    assert_eq!(new.len(), 10);
    password_step(&t).await;
    let res = t.post_json("/two-factor/challenge", json!({ "backup_code": old[1] })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "old codes are gone");
    assert!(t.post("/two-factor/challenge", json!({ "backup_code": new[0] })).await.status.is_redirection());
}

#[tokio::test]
async fn turning_off_clears_everything() {
    let t = TestApp::new().await;
    let (secret, _) = sam_with_two_factor(&t).await;
    password_step(&t).await;
    t.post("/two-factor/challenge", json!({ "code": code(&secret, 0), "trust_browser": true })).await;
    assert_eq!(t.request_json("DELETE", "/account/two-factor", json!({})).await.status.as_u16(), 423, "sudo");
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    let res = t.request("DELETE", "/account/two-factor", None).await;
    assert!(set_cookie(&res, "two_factor_trusted").is_some_and(|c| c.contains("Max-Age=0")), "forgets this browser");
    let page = t.visit("/account/two-factor").await.json();
    assert_eq!(page["props"]["status"], json!({ "enabled": false, "confirming": false, "backup_codes_left": 0 }));
    assert_eq!(page["props"]["devices"], json!([]));
    t.post("/logout", json!({})).await;
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_ne!(res.location(), Some("/two-factor"), "plain sign-in again");
}
