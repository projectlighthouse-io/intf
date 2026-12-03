//! Sessions, sign-in and account security as intf relies on them, pinned over HTTP before they
//! move from the toolkit's `session`/`auth` crates onto Laravel's. From an inventory of the
//! toolkit's own tests, limited to what intf uses.

mod common;

use common::{PASSWORD, TestApp, link_in_last_mail, path_of};
use laravel::axum::http::StatusCode;
use serde_json::json;
use server::rate_limit::{Feature, KeySpec, Per, RateLimit};

const UA_FIREFOX: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14.5; rv:128.0) Gecko/20100101 Firefox/128.0";

fn set_cookie<'a>(res: &'a common::Res, name: &str) -> Option<&'a str> {
    res.headers
        .get_all(laravel::axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with(&format!("{name}=")))
}

async fn sign_in(t: &TestApp, email: &str) -> common::Res {
    let res = t.post("/login", json!({ "email": email, "password": PASSWORD })).await;
    assert!(res.status.is_redirection(), "sign in {email}: {} {}", res.status, res.text());
    res
}

#[tokio::test]
async fn signing_in_starts_a_new_session_and_token() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    t.visit("/login").await;
    let (before, xsrf) = (t.cookie("session"), t.cookie("XSRF-TOKEN"));
    sign_in(&t, "sam@example.com").await;
    assert_ne!(t.cookie("session"), before, "no session fixation");
    assert_ne!(t.cookie("XSRF-TOKEN"), xsrf, "the token rotates on the same response");
    assert!(t.post("/teams", json!({ "name": "Lab" })).await.status.is_redirection(), "next post works as is");

    // The pre-login cookie is no one's session.
    let mine = t.jar();
    t.new_browser();
    t.set_cookie("session", &before.expect("a session before sign-in"));
    assert_eq!(t.visit("/account").await.location(), Some("/login"));
    t.set_jar(mine);
}

#[tokio::test]
async fn signing_out_ends_that_session_for_good() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let old = t.cookie("session").expect("session");
    assert_eq!(t.post("/logout", json!({})).await.location(), Some("/login"));
    t.new_browser();
    t.set_cookie("session", &old);
    assert_eq!(t.visit("/account").await.location(), Some("/login"), "the old cookie is dead");
}

#[tokio::test]
async fn guests_and_members_are_kept_apart() {
    let t = TestApp::new().await;
    assert_eq!(t.request_json("GET", "/account", json!({})).await.status, StatusCode::UNAUTHORIZED, "JSON: 401");
    assert_eq!(t.post("/logout", json!({})).await.location(), Some("/login"));
    t.register_sam().await;
    for path in ["/login", "/register", "/forgot-password"] {
        assert_eq!(t.visit(path).await.location(), Some("/"), "signed in: {path} sends home");
    }
}

#[tokio::test]
async fn a_wrong_csrf_token_is_419() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.set_cookie("XSRF-TOKEN", "wrong");
    assert_eq!(t.post("/teams", json!({ "name": "Lab" })).await.status.as_u16(), 419);
}

#[tokio::test]
async fn unknown_and_wrong_sign_ins_look_the_same() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    let wrong = t.post_json("/login", json!({ "email": "sam@example.com", "password": "wrong password!" })).await;
    let unknown = t.post_json("/login", json!({ "email": "nobody@example.com", "password": PASSWORD })).await;
    assert_eq!((wrong.status, unknown.status), (StatusCode::UNPROCESSABLE_ENTITY, StatusCode::UNPROCESSABLE_ENTITY));
    assert_eq!(wrong.json()["errors"], unknown.json()["errors"], "no hint which emails have accounts");
}

#[tokio::test]
async fn login_throttle_is_per_address_and_ip_and_success_clears_it() {
    let t = TestApp::with(|c| {
        c.server.trusted_proxies = vec!["127.0.0.1/32".parse().expect("net")];
        c.rate_limits.insert(
            Feature::Login,
            RateLimit { per: Per::Minute, max: 2, by: KeySpec::try_from("ip+email".to_owned()).expect("spec") },
        );
    })
    .await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    let wrong = json!({ "email": "sam@example.com", "password": "wrong password!" });

    // A failure, then a success: the count starts over.
    t.post_json("/login", wrong.clone()).await;
    sign_in(&t, "sam@example.com").await;
    t.post("/logout", json!({})).await;
    for _ in 0..2 {
        let res = t.post_json("/login", wrong.clone()).await;
        assert!(!res.text().contains("Too many"), "cleared by the success: {}", res.text());
    }
    // Now blocked, whatever the case of the address.
    let res = t.post_json("/login", json!({ "email": "Sam@Example.COM", "password": PASSWORD })).await;
    assert!(res.json()["errors"]["email"].to_string().contains("Too many"), "{}", res.text());
    // Another address from here isn't.
    let other = t.post_json("/login", json!({ "email": "ada@example.com", "password": "wrong password!" })).await;
    assert!(!other.text().contains("Too many"), "{}", other.text());
    // The same address from another client (through a trusted proxy) isn't either.
    let creds = json!({ "email": "sam@example.com", "password": PASSWORD });
    let res = t.send_headers("POST", "/login", Some(creds), true, &[("x-forwarded-for", "203.0.113.9".into())]).await;
    assert!(res.status.is_redirection(), "{} {}", res.status, res.text());
}

#[tokio::test]
async fn an_account_without_a_password_cant_use_one() {
    let t = TestApp::new().await;
    t.register_sam().await;
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE users SET password_hash = NULL WHERE email = 'sam@example.com'").execute(p).await.map(drop)
    })
    .expect("no password");
    let res = t.post_json("/account/password", json!({ "current_password": PASSWORD, "password": "a new long passphrase", "password_confirmation": "a new long passphrase" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text());
    assert!(
        res.json()["errors"]["current_password"].is_string() || res.json()["errors"]["current_password"].is_array()
    );
    let res = t.post_json("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    t.post("/logout", json!({})).await;
    let res = t.post_json("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn an_older_password_hash_still_signs_in_and_is_upgraded() {
    use argon2::{Algorithm, Argon2, Params, PasswordHasher, Version, password_hash::SaltString};
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    // A weaker argon2id hash than today's, as an older build (or an older deploy) wrote it.
    let weak = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(8192, 1, 1, None).expect("params"));
    let salt = SaltString::encode_b64(b"intf-test-salt16").expect("salt");
    let old = weak.hash_password(PASSWORD.as_bytes(), &salt).expect("hash").to_string();
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE users SET password_hash = $1 WHERE email = 'sam@example.com'")
            .bind(&old)
            .execute(p)
            .await
            .map(drop)
    })
    .expect("old hash");

    sign_in(&t, "sam@example.com").await;
    let now: String = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT password_hash FROM users WHERE email = 'sam@example.com'").fetch_one(p).await
    })
    .expect("hash");
    assert_ne!(now, old, "rehashed on sign-in");
    t.post("/logout", json!({})).await;
    sign_in(&t, "sam@example.com").await;
}

#[tokio::test]
async fn remember_me_outlives_the_session_until_sign_out() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD, "remember": true })).await;
    assert!(set_cookie(&res, "remember_web").is_some(), "remember cookie set");
    let remember = t.cookie("remember_web").expect("remember");

    // A browser with only that cookie is signed back in, with a new session.
    t.new_browser();
    t.set_cookie("remember_web", &remember);
    let res = t.visit("/account").await;
    assert_eq!(res.json()["component"], "account/show", "{} {}", res.status, res.text());
    assert!(set_cookie(&res, "session").is_some());

    let out = t.post("/logout", json!({})).await;
    assert!(set_cookie(&out, "remember_web").is_some_and(|c| c.to_ascii_lowercase().contains("max-age=0")), "expired");
    t.new_browser();
    t.set_cookie("remember_web", &remember);
    assert_eq!(t.visit("/account").await.location(), Some("/login"), "dead after sign-out");

    t.new_browser();
    t.set_cookie("remember_web", "forged");
    assert_eq!(t.visit("/account").await.location(), Some("/login"));
}

#[tokio::test]
async fn changing_the_password_rotates_everything_but_this_browser() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD, "remember": true })).await;
    let (old_session, old_remember) = (t.cookie("session").expect("s"), t.cookie("remember_web").expect("r"));
    let new = "a much longer new passphrase";

    let wrong = t
        .post_json(
            "/account/password",
            json!({ "current_password": "not it at all", "password": new, "password_confirmation": new }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!wrong.json()["errors"]["current_password"].is_null(), "{}", wrong.text());

    let res = t
        .post(
            "/account/password",
            json!({ "current_password": PASSWORD, "password": new, "password_confirmation": new }),
        )
        .await;
    assert_eq!(res.location(), Some("/account"), "{}", res.text());
    assert_ne!(t.cookie("session").as_deref(), Some(old_session.as_str()), "new session");
    assert!(set_cookie(&res, "remember_web").is_some_and(|c| c.to_ascii_lowercase().contains("max-age=0")));
    let page = t.visit("/account").await.json();
    assert_eq!(page["component"], "account/show", "this browser stays in");
    assert!(page["props"]["status"].is_string(), "a status flash: {page}");
    assert!(t.visit("/account").await.json()["props"]["status"].is_null(), "shown once");

    for (name, value) in [("session", old_session), ("remember_web", old_remember)] {
        t.new_browser();
        t.set_cookie(name, &value);
        assert_eq!(t.visit("/account").await.location(), Some("/login"), "old {name} cookie is dead");
    }
}

#[tokio::test]
async fn reset_links_are_single_use_rate_limited_and_bound_to_the_address() {
    let t = TestApp::new().await;
    t.register_sam().await;
    t.post("/logout", json!({})).await;
    t.post("/forgot-password", json!({ "email": "sam@example.com" })).await;
    let sent = t.mail.sent().len();
    t.post("/forgot-password", json!({ "email": "sam@example.com" })).await;
    assert_eq!(t.mail.sent().len(), sent, "one link a minute");

    let link = link_in_last_mail(&t, "sam@example.com");
    let token = t.visit(&path_of(&link)).await.json()["props"]["token"].as_str().expect("token").to_owned();
    let new = "a much longer new passphrase";
    let body = |email: &str| json!({ "token": token, "email": email, "password": new, "password_confirmation": new });
    let res = t.post_json("/reset-password", body("other@example.com")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "the token is Sam's, not anyone's");
    assert!(t.post("/reset-password", body("sam@example.com")).await.status.is_redirection());
    t.new_browser(); // a reset signs you in; try the link again as a stranger
    let again = t.post_json("/reset-password", body("sam@example.com")).await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "used once");

    let stored: Option<String> = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT CAST(token_hash AS TEXT) FROM password_resets").fetch_optional(p).await
    })
    .unwrap_or_default();
    assert_ne!(stored.as_deref(), Some(token.as_str()), "only a hash is kept");
}

#[tokio::test]
async fn email_verification_resend_and_bad_links() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.post_json("/email/verification-notification", json!({})).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "just sent one: wait");

    let res = t.get("/verify-email/bogus").await;
    assert!(res.status.is_redirection());
    let page = t.visit("/verify-email").await.json();
    assert!(page["props"]["status"].is_string(), "the invalid-link message: {page}");

    let link = link_in_last_mail(&t, "sam@example.com");
    assert_eq!(t.get(&path_of(&link)).await.location(), Some("/"), "signed in: straight home");
    assert_eq!(t.visit("/verify-email").await.location(), Some("/"), "verified");
}

#[tokio::test]
async fn changing_the_email_waits_for_the_new_address() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.register_sam().await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    // Sign-up just sent a verification link: another has to wait a minute.
    let res = t.request_json("PATCH", "/account", json!({ "name": "Sam", "email": "new@example.com" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.json()["errors"]["email"].to_string().contains("Wait"), "{}", res.text());
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE email_verifications SET created_at = $1")
            .bind(domain::time::Stamp(domain::time::Timestamp::now().minus(std::time::Duration::from_secs(120))))
            .execute(p)
            .await
            .map(drop)
    })
    .expect("aged");
    let res = t.request("PATCH", "/account", Some(json!({ "name": "Sam", "email": "new@example.com" }))).await;
    assert_eq!(res.location(), Some("/account"), "{}", res.text());
    assert!(t.mail.sent().iter().any(|m| m.to == "new@example.com"), "a link to the new address");
    assert_eq!(t.visit("/account").await.json()["props"]["profile"]["email"], "sam@example.com", "not yet");

    let link = link_in_last_mail(&t, "new@example.com");
    t.get(&path_of(&link)).await;
    assert_eq!(t.visit("/account").await.json()["props"]["profile"]["email"], "new@example.com");
    t.post("/logout", json!({})).await;
    sign_in(&t, "new@example.com").await;

    // Someone else's address is taken.
    let sam = t.jar();
    t.register_eve().await;
    t.set_jar(sam);
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE email_verifications SET created_at = $1")
            .bind(domain::time::Stamp(domain::time::Timestamp::now().minus(std::time::Duration::from_secs(120))))
            .execute(p)
            .await
            .map(drop)
    })
    .expect("aged");
    let res = t.request_json("PATCH", "/account", json!({ "name": "Sam", "email": "eve@example.com" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!res.json()["errors"]["email"].is_null());
}

#[tokio::test]
async fn sudo_mode_asks_once_and_returns_where_you_were() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let res = t.request("PATCH", "/account", Some(json!({ "name": "Sam K", "email": "sam@example.com" }))).await;
    assert_eq!(res.location(), Some("/account/confirm-password"));
    let res = t.request_json("PATCH", "/account", json!({ "name": "Sam K", "email": "sam@example.com" })).await;
    assert_eq!(res.status.as_u16(), 423, "JSON clients: Locked");
    let wrong = t.post_json("/account/confirm-password", json!({ "password": "not it at all" })).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!wrong.json()["errors"]["password"].is_null());

    // A page that needed it sends you back after confirming, once.
    let referer = ("referer", "http://localhost:3000/account/two-factor".to_owned());
    let host = ("host", "localhost:3000".to_owned());
    let res = t.send_headers("DELETE", "/account/sessions", None, true, &[referer, host]).await;
    assert_eq!(res.location(), Some("/account/confirm-password"));
    let res = t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert_eq!(res.location(), Some("/account/two-factor"), "back where the user was");
    let res = t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert_eq!(res.location(), Some("/account"), "used once");

    let t = TestApp::new().await;
    t.register_sam().await;
    let foreign = ("referer", "https://evil.example/account/two-factor".to_owned());
    t.send_headers("DELETE", "/account/sessions", None, true, &[foreign]).await;
    let res = t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert_eq!(res.location(), Some("/account"), "a foreign Referer is ignored");
}

#[tokio::test]
async fn browsers_are_listed_and_can_be_signed_out() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.register_sam().await;
    let laptop = t.jar();
    t.new_browser();
    t.send_headers(
        "POST",
        "/login",
        Some(json!({ "email": "sam@example.com", "password": PASSWORD })),
        true,
        &[("user-agent", UA_FIREFOX.into())],
    )
    .await;
    let firefox = t.jar();
    t.register_eve().await;
    let eve = t.jar();

    t.set_jar(laptop.clone());
    let page = t.visit("/account").await.json();
    let sessions = page["props"]["sessions"].as_array().expect("sessions").clone();
    assert_eq!(sessions.len(), 2, "Sam's two browsers, not Eve's: {sessions:?}");
    assert_eq!(sessions.iter().filter(|s| s["current"] == true).count(), 1);
    let other = sessions.iter().find(|s| s["current"] == false).expect("firefox");
    assert!(other["device"].as_str().unwrap_or_default().contains("Firefox"), "{other}");
    let id = other["uuid"].as_str().or_else(|| other["id"].as_str()).expect("session id").to_owned();

    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    // Eve's session can't be ended from Sam's account.
    t.set_jar(eve.clone());
    let eves = t.visit("/account").await.json()["props"]["sessions"][0].clone();
    let eves = eves["uuid"].as_str().or_else(|| eves["id"].as_str()).expect("eve's").to_owned();
    t.set_jar(laptop.clone());
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert_eq!(t.request("DELETE", &format!("/account/sessions/{eves}"), None).await.status, StatusCode::NOT_FOUND);

    let laptop = t.jar();
    assert!(t.request("DELETE", &format!("/account/sessions/{id}"), None).await.status.is_redirection());
    t.set_jar(firefox);
    assert_eq!(t.visit("/account").await.location(), Some("/login"), "that browser is out");
    t.set_jar(eve);
    assert_eq!(t.visit("/account").await.json()["component"], "account/show", "Eve is untouched");
    t.set_jar(laptop);
    assert_eq!(t.visit("/account").await.json()["props"]["sessions"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn password_confirmation_is_limited_like_sign_in() {
    let t = TestApp::with(|c| {
        c.rate_limits.insert(
            Feature::Login,
            RateLimit { per: Per::Minute, max: 2, by: KeySpec::try_from("ip+email".to_owned()).expect("spec") },
        );
    })
    .await;
    t.register_sam().await;
    for _ in 0..2 {
        let res = t.post_json("/account/confirm-password", json!({ "password": "not it at all" })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let res = t.post_json("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert!(
        res.json()["errors"]["password"].to_string().contains("Too many"),
        "a stolen session can't keep guessing: {}",
        res.text()
    );
    let new = "a much longer new passphrase";
    let res = t
        .post_json(
            "/account/password",
            json!({ "current_password": PASSWORD, "password": new, "password_confirmation": new }),
        )
        .await;
    assert!(
        res.json()["errors"]["current_password"].to_string().contains("Too many"),
        "one key for both: {}",
        res.text()
    );
}

#[tokio::test]
async fn a_password_reset_signs_out_every_other_browser() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let laptop = t.jar();
    t.new_browser();
    t.post("/forgot-password", json!({ "email": "sam@example.com" })).await;
    let link = link_in_last_mail(&t, "sam@example.com");
    let token = t.visit(&path_of(&link)).await.json()["props"]["token"].as_str().expect("token").to_owned();
    let new = "a much longer new passphrase";
    let res = t
        .post(
            "/reset-password",
            json!({ "token": token, "email": "sam@example.com", "password": new, "password_confirmation": new }),
        )
        .await;
    assert!(res.status.is_redirection(), "{}", res.text());
    assert_eq!(t.visit("/account").await.json()["component"], "account/show", "this browser is in");
    t.set_jar(laptop);
    assert_eq!(t.visit("/account").await.location(), Some("/login"), "the other session ended, unasked");
}
