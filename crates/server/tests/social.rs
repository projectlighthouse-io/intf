//! Sign-in with GitHub or Google: off unless configured, and who a provider user becomes.

mod common;

use common::TestApp;
use laravel::axum::http::StatusCode;
use server::{
    social::{ProviderConfig, SocialError, SocialUser},
    users::UserStore,
};

fn github(id: &str, email: &str, verified: Option<bool>) -> SocialUser {
    SocialUser {
        provider: "github",
        id: id.into(),
        name: Some("Sam".into()),
        username: Some("sam".into()),
        email: Some(email.into()),
        email_verified: verified,
        avatar: None,
        token: "t".into(),
        refresh_token: None,
    }
}

#[tokio::test]
async fn providers_are_off_unless_configured() {
    let t = TestApp::new().await;
    assert_eq!(t.get("/auth/github").await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.get("/auth/google").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn github_redirect_asks_for_the_verified_email() {
    let t = TestApp::with(|c| {
        c.socialite.github = Some(ProviderConfig {
            client_id: "abc".into(),
            client_secret: "shh".into(),
            redirect_url: "http://localhost:3000/auth/github/callback".into(),
            scopes: None,
            base_url: None,
        });
    })
    .await;
    let res = t.get("/auth/github").await;
    assert!(res.status.is_redirection());
    let to = res.location().expect("location");
    assert!(to.starts_with("https://github.com/login/oauth/authorize?"), "{to}");
    for part in ["client_id=abc", "state=", "code_challenge=", "user%3Aemail"] {
        assert!(to.contains(part), "{part} in {to}");
    }
    assert_eq!(t.get("/auth/google").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn who_a_provider_user_becomes() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let users = UserStore { pool: t.app.pool.clone() };
    // `UserStore` runs on Laravel models: called directly, it needs the app's context.
    t.laravel
        .scope(async || {
            // An unverified email proves nothing.
            let r = users.find_or_create_social(&github("1", "sam@example.com", None), None, false, false).await;
            assert!(matches!(r, Err(SocialError::UnverifiedEmail)), "{r:?}");

            // A stranger can't make an account while sign-up is closed.
            let r = users.find_or_create_social(&github("2", "eve@example.com", Some(true)), None, false, false).await;
            assert!(matches!(r, Err(SocialError::RegistrationClosed)), "{r:?}");

            // Sam hasn't verified the address yet: whoever signed up with it may not own it, so a
            // provider that vouches for it doesn't join that account.
            let r = users.find_or_create_social(&github("1", "SAM@example.com", Some(true)), None, false, false).await;
            assert!(matches!(r, Err(SocialError::UnverifiedAccount)), "{r:?}");
            store::run!(&t.app.pool, |p| {
                sqlx::query("UPDATE users SET email_verified_at = 1 WHERE email = 'sam@example.com'")
                    .execute(p)
                    .await
                    .map(drop)
            })
            .expect("verified");

            // The same verified email is Sam; then the provider id alone finds Sam.
            let (sam, was_linked) = users
                .find_or_create_social(&github("1", "SAM@example.com", Some(true)), None, false, false)
                .await
                .expect("linked");
            assert_eq!(sam.email, "sam@example.com");
            assert!(!was_linked, "linked just now");
            let (again, was_linked) = users
                .find_or_create_social(&github("1", "other@example.com", None), None, false, false)
                .await
                .expect("by id");
            assert_eq!(again.id, sam.id);
            assert!(was_linked);

            // Unlinking the only provider is fine while Sam has a password.
            users.unlink_social(&sam, "github", 0).await.expect("unlink");
        })
        .await;
}

#[tokio::test]
async fn linking_a_new_provider_while_signed_in_needs_sudo() {
    let t = TestApp::new().await;
    t.register_sam().await;
    let users = UserStore { pool: t.app.pool.clone() };
    // `UserStore` runs on Laravel models: called directly, it needs the app's context.
    t.laravel
        .scope(async || {
            let sam = users.find_or_create_social(&github("9", "x@example.com", None), None, false, false).await;
            assert!(sam.is_err(), "nobody signed in, nothing verified");
            let me: i64 = t.user_id("sam@example.com").await;
            let current = users.by_id(me).await.expect("db").expect("sam");

            // A stolen session can't attach the thief's provider account: it needs a recent confirmation.
            let r = users
                .find_or_create_social(&github("7", "thief@example.com", Some(true)), Some(&current), false, false)
                .await;
            assert!(matches!(r, Err(SocialError::NeedsConfirmation)), "{r:?}");
            let (linked, was_linked) = users
                .find_or_create_social(&github("7", "thief@example.com", Some(true)), Some(&current), true, false)
                .await
                .expect("linked after confirming");
            assert_eq!((linked.id, was_linked), (current.id, false), "a new link, which never grants sudo");
        })
        .await;
}
