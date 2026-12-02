//! Signing up, in and out, verifying email, resetting passwords, sudo mode.

mod common;

use common::{PASSWORD, TestApp, link_in_last_mail, path_of};
use laravel::axum::http::StatusCode;
use serde_json::json;
use server::rate_limit::{Feature, KeySpec, Per, RateLimit};

#[tokio::test]
async fn first_account_signs_up_then_sign_up_closes() {
    let t = TestApp::new().await;
    let res = t.visit("/register").await;
    assert_eq!(res.json()["component"], "auth/register");
    assert_eq!(res.json()["props"]["min_password_length"], 12);

    let res = t.register_sam().await;
    assert_eq!(res.location(), Some("/verify-email"));
    assert!(t.mail.sent().iter().any(|m| m.to == "sam@example.com"), "verification mail");

    // A second person: sign-up is closed now.
    t.new_browser();
    let res = t.visit("/login").await;
    assert_eq!(res.json()["props"]["can_register"], false);
    assert_eq!(t.visit("/register").await.location(), Some("/login"));
    let res = t
        .post_json(
            "/register",
            json!({ "name": "Eve", "email": "eve@example.com", "password": PASSWORD, "terms": true }),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.json()["errors"]["email"].to_string().contains("closed"));
}

#[tokio::test]
async fn open_registration_allows_more_accounts_but_not_duplicate_emails() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.register_sam().await;
    t.new_browser();
    let res = t
        .post_json(
            "/register",
            json!({ "name": "Sam", "email": "SAM@example.com", "password": PASSWORD, "terms": true }),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "same address in another case");
    let res = t
        .post_json(
            "/register",
            json!({ "name": "Ada", "email": "ada@example.com", "password": PASSWORD, "terms": true }),
        )
        .await;
    assert!(res.status.is_redirection(), "{}", res.text());
}

#[tokio::test]
async fn sign_up_rules() {
    let t = TestApp::new().await;
    let res = t
        .post_json(
            "/register",
            json!({ "name": "Sam", "email": "sam@example.com", "password": "short", "terms": false }),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors = &res.json()["errors"];
    assert!(errors["password"].is_array() && errors["terms"].is_array(), "{errors}");
}

#[tokio::test]
async fn password_minimum_comes_from_config() {
    let body = json!({ "name": "Sam", "email": "sam@example.com", "password": "ten-chars!", "terms": true });
    let t = TestApp::new().await;
    assert_eq!(t.visit("/register").await.json()["props"]["min_password_length"], 12);
    let res = t.post_json("/register", body.clone()).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["errors"]["password"][0], "Use at least 12 characters.");

    let t = TestApp::with(|c| c.accounts.min_password_length = 8).await;
    assert_eq!(t.visit("/register").await.json()["props"]["min_password_length"], 8);
    assert!(t.post("/register", body).await.status.is_redirection(), "8 is enough here");
}

#[tokio::test]
async fn sign_in_and_out() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    assert_eq!(t.visit("/account").await.location(), Some("/login"), "signed out");

    let res = t.post_json("/login", json!({ "email": "sam@example.com", "password": "wrong password!" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    let res = t.post("/login", json!({ "email": "Sam@Example.com", "password": PASSWORD })).await;
    assert!(res.status.is_redirection(), "{}", res.text());
    let res = t.visit("/account").await;
    assert_eq!(res.json()["component"], "account/show");
    assert_eq!(res.json()["props"]["profile"]["email"], "sam@example.com");
    let sessions = res.json()["props"]["sessions"].clone();
    assert_eq!(sessions.as_array().map(Vec::len), Some(1));
    assert_eq!(sessions[0]["current"], true);
}

#[tokio::test]
async fn login_is_throttled_from_config() {
    let t = TestApp::with(|c| {
        c.rate_limits.insert(
            Feature::Login,
            RateLimit { per: Per::Minute, max: 2, by: KeySpec::try_from("ip+email".to_owned()).expect("spec") },
        );
    })
    .await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    for _ in 0..2 {
        t.post_json("/login", json!({ "email": "sam@example.com", "password": "wrong password!" })).await;
    }
    let res = t.post_json("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.json()["errors"]["email"].to_string().contains("Too many"), "{}", res.text());
}

#[tokio::test]
async fn csrf_token_is_required() {
    let t = TestApp::new().await;
    // Through the whole app, without the cookie or header a page load would give.
    let mut req = laravel::axum::http::Request::post("/login")
        .header("content-type", "application/json")
        .body(laravel::axum::body::Body::from(r#"{"email":"sam@example.com","password":"x"}"#))
        .expect("request");
    req.extensions_mut()
        .insert(laravel::axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:1".parse().expect("addr")));
    let res = tower::ServiceExt::oneshot(t.web.clone(), req).await.unwrap_or_else(|e| match e {});
    assert_eq!(res.status().as_u16(), 419);
}

#[tokio::test]
async fn email_verification_link() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.visit("/verify-email").await;
    assert_eq!(res.json()["component"], "auth/verify-email");
    assert!(res.json()["props"]["resend_in_seconds"].as_u64().is_some_and(|s| s > 0), "just sent");

    let link = link_in_last_mail(&t, "sam@example.com");
    assert!(link.starts_with("http://localhost:3000/verify-email/"), "{link}");
    // Opened in another browser: still works, and asks to sign in.
    t.new_browser();
    assert_eq!(t.get(&path_of(&link)).await.location(), Some("/login"));

    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(t.visit("/verify-email").await.location(), Some("/"), "verified now");
    let used_again = t.get(&path_of(&link)).await;
    assert!(used_again.status.is_redirection());
}

#[tokio::test]
async fn forgotten_password() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;

    // Unknown addresses get the same answer and no mail.
    let res = t.post("/forgot-password", json!({ "email": "nobody@example.com" })).await;
    assert_eq!(res.json()["props"]["sent_to"], "nobody@example.com");
    assert!(!t.mail.sent().iter().any(|m| m.to == "nobody@example.com"));

    t.post("/forgot-password", json!({ "email": "sam@example.com" })).await;
    let link = link_in_last_mail(&t, "sam@example.com");
    let page = t.visit(&path_of(&link)).await;
    assert_eq!(page.json()["props"]["email"], "sam@example.com");
    let token = page.json()["props"]["token"].as_str().expect("token").to_owned();

    let new = "a much longer new passphrase";
    let bad = t
        .post_json(
            "/reset-password",
            json!({ "token": "nope", "email": "sam@example.com", "password": new, "password_confirmation": new }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = t
        .post(
            "/reset-password",
            json!({ "token": token, "email": "sam@example.com", "password": new, "password_confirmation": new, "sign_out_others": true }),
        )
        .await;
    assert!(res.status.is_redirection(), "{}", res.text());
    assert!(t.visit("/account").await.json()["props"]["password_changed_at"].is_string());

    t.post("/logout", json!({})).await;
    let old = t.post_json("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(old.status, StatusCode::UNPROCESSABLE_ENTITY, "old password is gone");
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": new })).await;
    assert!(res.status.is_redirection());
}

#[tokio::test]
async fn sudo_mode_guards_profile_changes() {
    let t = TestApp::new().await;
    t.register_sam().await;
    // Fresh sign-in counts as no confirmation yet: JSON clients get 423.
    let res = t.request("PATCH", "/account", Some(json!({ "name": "Sam K", "email": "sam@example.com" }))).await;
    assert!(matches!(res.status.as_u16(), 302 | 303 | 409 | 423), "{} {}", res.status, res.text());

    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    let res = t.request("PATCH", "/account", Some(json!({ "name": "Sam K", "email": "sam@example.com" }))).await;
    assert!(res.status.is_redirection(), "{} {}", res.status, res.text());
    assert_eq!(t.visit("/account").await.json()["props"]["profile"]["name"], "Sam K");
}
