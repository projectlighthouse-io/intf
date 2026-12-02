//! Passkeys up to the browser: ceremony options, refusals, sudo mode, listing.
//! Real ceremonies run against webauthn-rs' software authenticator (`ceremonies` below).

mod common;

use common::{PASSWORD, TestApp};
use laravel::axum::http::StatusCode;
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

// Real ceremonies over HTTP with webauthn-rs' software authenticator: the behaviour the
// toolkit `passkeys` crate gives intf today, pinned before passkeys are rebuilt on Laravel's
// auth (same table, same stored credential format).
mod ceremonies {
    // `.into()` for the credential id: its type depends on webauthn-rs features.
    #![allow(clippy::useless_conversion)]

    use super::common::{PASSWORD, TestApp};
    use laravel::axum::http::StatusCode;
    use serde_json::{Value, json};
    use webauthn_authenticator_rs::{WebauthnAuthenticator, softpasskey::SoftPasskey};
    use webauthn_rs_proto::{AllowCredentials, CreationChallengeResponse, RequestChallengeResponse};

    fn origin() -> url::Url {
        url::Url::parse("http://localhost:3000").expect("origin")
    }

    /// A registered key: its credential id and the user handle it was made for.
    struct Key {
        soft: SoftPasskey,
        id: Vec<u8>,
        handle: Value,
    }

    /// Register a software passkey named `name` for whoever is signed in (sudo first).
    async fn register(t: &TestApp, name: &str) -> Key {
        t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
        let options = t.post_json("/account/passkeys/options", json!({})).await.json();
        assert_eq!(options["publicKey"]["authenticatorSelection"]["residentKey"], "preferred");
        let handle = options["publicKey"]["user"]["id"].clone();
        let options: CreationChallengeResponse = serde_json::from_value(options).expect("creation options");
        let mut soft = SoftPasskey::new(true);
        let answer = soft.do_registration(origin(), options).expect("registered");
        let id: Vec<u8> = answer.raw_id.clone().into();
        let res = t.post("/account/passkeys", json!({ "name": name, "credential": answer })).await;
        assert_eq!(res.location(), Some("/account"), "{} {}", res.status, res.text());
        Key { soft, id, handle }
    }

    /// Answer `options` with `key`. SoftPasskey signs only for listed credentials and keeps no
    /// user handle, so both are filled in, as a browser's authenticator would.
    fn answer(key: &mut Key, options: Value) -> Value {
        let mut options: RequestChallengeResponse = serde_json::from_value(options).expect("request options");
        if options.public_key.allow_credentials.is_empty() {
            options.public_key.allow_credentials.push(AllowCredentials {
                type_: "public-key".into(),
                id: key.id.clone().into(),
                transports: None,
            });
        }
        let answer = key.soft.do_authentication(origin(), options).expect("signed");
        let mut answer = serde_json::to_value(answer).expect("json");
        answer["response"]["userHandle"] = key.handle.clone();
        answer
    }

    #[tokio::test]
    async fn register_once_per_ceremony_and_keep_one_handle() {
        let t = TestApp::new().await;
        t.register_sam().await;
        let first = register(&t, "  MacBook  ").await;
        let page = t.visit("/account").await.json();
        assert_eq!(page["props"]["passkeys"][0]["name"], "MacBook", "trimmed");

        let options = t.post_json("/account/passkeys/options", json!({})).await.json();
        assert_eq!(
            options["publicKey"]["excludeCredentials"].as_array().map(Vec::len),
            Some(1),
            "existing key excluded"
        );
        assert_eq!(options["publicKey"]["user"]["id"], first.handle, "one handle per user");
        let options: CreationChallengeResponse = serde_json::from_value(options).expect("options");
        let mut soft = SoftPasskey::new(true);
        let answer = soft.do_registration(origin(), options).expect("registered");
        let body = json!({ "name": "Phone", "credential": answer });
        assert!(t.post("/account/passkeys", body.clone()).await.status.is_redirection());
        let again = t.post_json("/account/passkeys", body).await;
        assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "the ceremony is used up");
        let names: Vec<_> = t.visit("/account").await.json()["props"]["passkeys"]
            .as_array()
            .expect("passkeys")
            .iter()
            .map(|p| p["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(names, ["Phone", "MacBook"], "newest first");
    }

    #[tokio::test]
    async fn passwordless_sign_in_skips_two_factor_and_is_single_use() {
        let t = TestApp::new().await;
        t.register_sam().await;
        let mut key = register(&t, "MacBook").await;
        t.post("/account/two-factor", json!({})).await; // turning 2FA on doesn't matter for passkeys
        t.post("/logout", json!({})).await;

        let options = t.post_json("/login/passkey/options", json!({})).await.json();
        assert_eq!(options["publicKey"]["allowCredentials"], json!([]), "discoverable: no list");
        let credential = answer(&mut key, options);
        let res = t.post("/login/passkey", json!({ "credential": credential.clone() })).await;
        assert!(
            res.status.is_redirection() && res.location() != Some("/two-factor"),
            "{} {:?}",
            res.status,
            res.location()
        );
        assert_eq!(t.visit("/account").await.json()["component"], "account/show");

        t.post("/logout", json!({})).await;
        let replay = t.post_json("/login/passkey", json!({ "credential": credential })).await;
        assert_eq!(replay.status, StatusCode::UNPROCESSABLE_ENTITY, "an answer works once");

        let options = t.post_json("/login/passkey/options", json!({})).await.json();
        let mut credential = answer(&mut key, options);
        credential["response"]["userHandle"] = json!("AAAAAAAAAAAAAAAAAAAAAA");
        let res = t.post_json("/login/passkey", json!({ "credential": credential })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "the handle must match");
    }

    #[tokio::test]
    async fn a_removed_passkey_cant_sign_in() {
        let t = TestApp::new().await;
        t.register_sam().await;
        let mut key = register(&t, "MacBook").await;
        let uuid = t.visit("/account").await.json()["props"]["passkeys"][0]["uuid"].as_str().expect("uuid").to_owned();
        t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
        assert!(t.request("DELETE", &format!("/account/passkeys/{uuid}"), None).await.status.is_redirection());
        t.post("/logout", json!({})).await;
        let options = t.post_json("/login/passkey/options", json!({})).await.json();
        let credential = answer(&mut key, options);
        let res = t.post_json("/login/passkey", json!({ "credential": credential })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    /// Sam with two-factor on and a passkey; signed out.
    async fn sam_with_both(t: &TestApp) -> Key {
        t.register_sam().await;
        let key = register(t, "MacBook").await;
        t.post("/account/two-factor", json!({})).await;
        let secret =
            t.visit("/account/two-factor").await.json()["props"]["setup"]["secret"].as_str().expect("s").to_owned();
        let bytes = totp_rs::Secret::Encoded(secret).to_bytes().expect("base32");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_secs();
        let code = totp_rs::TOTP::new_unchecked(totp_rs::Algorithm::SHA1, 6, 1, 30, bytes).generate(now - 30);
        t.post("/account/two-factor/confirm", json!({ "code": code })).await;
        t.post("/logout", json!({})).await;
        key
    }

    #[tokio::test]
    async fn a_passkey_is_a_second_factor_that_can_trust_and_remember() {
        let t = TestApp::new().await;
        let mut key = sam_with_both(&t).await;
        let res = t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD, "remember": true })).await;
        assert_eq!(res.location(), Some("/two-factor"));
        let options = t.post_json("/two-factor/passkey/options", json!({})).await.json();
        let credential = answer(&mut key, options);
        let res = t.post("/two-factor/passkey", json!({ "credential": credential.clone(), "trust": true })).await;
        assert!(res.status.is_redirection(), "{} {}", res.status, res.text());
        assert!(t.cookie("two_factor_trusted").is_some(), "trusted");
        assert!(t.cookie("remember_web").is_some(), "remember kept from the password step");
        assert_eq!(t.visit("/account").await.json()["component"], "account/show");
        let replay = t.post("/two-factor/passkey", json!({ "credential": credential.clone() })).await;
        assert_eq!(replay.location(), Some("/"), "signed in: guest-only routes send home");
        t.new_browser();
        let replay = t.post("/two-factor/passkey", json!({ "credential": credential })).await;
        assert_eq!(replay.location(), Some("/login"), "nothing pending in another browser");
    }

    #[tokio::test]
    async fn no_passkeys_means_no_passkey_second_factor() {
        let t = TestApp::new().await;
        t.register_sam().await;
        t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
        t.post("/account/two-factor", json!({})).await;
        let secret =
            t.visit("/account/two-factor").await.json()["props"]["setup"]["secret"].as_str().expect("s").to_owned();
        let bytes = totp_rs::Secret::Encoded(secret).to_bytes().expect("base32");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_secs();
        let code = totp_rs::TOTP::new_unchecked(totp_rs::Algorithm::SHA1, 6, 1, 30, bytes).generate(now - 30);
        t.post("/account/two-factor/confirm", json!({ "code": code })).await;
        t.post("/logout", json!({})).await;
        t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
        let res = t.post_json("/two-factor/passkey/options", json!({})).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text());
    }

    #[tokio::test]
    async fn an_answer_for_another_browsers_challenge_is_refused() {
        let t = TestApp::new().await;
        t.register_sam().await;
        let mut key = register(&t, "MacBook").await;
        t.post("/logout", json!({})).await;
        t.new_browser();
        let options_a = t.post_json("/login/passkey/options", json!({})).await.json();
        t.new_browser();
        t.post_json("/login/passkey/options", json!({})).await;
        let res = t.post_json("/login/passkey", json!({ "credential": answer(&mut key, options_a) })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "B's session has B's challenge");
    }

    #[tokio::test]
    async fn a_passkey_confirms_sudo_mode() {
        let t = TestApp::new().await;
        t.register_sam().await;
        let mut key = register(&t, "MacBook").await;
        t.post("/logout", json!({})).await;
        t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
        assert_eq!(t.request_json("POST", "/account/passkeys/options", json!({})).await.status.as_u16(), 423);
        let options = t.post_json("/account/confirm-password/passkey/options", json!({})).await.json();
        let res = t.post("/account/confirm-password/passkey", json!({ "credential": answer(&mut key, options) })).await;
        assert_eq!(res.location(), Some("/account"), "{} {}", res.status, res.text());
        assert_eq!(t.post_json("/account/passkeys/options", json!({})).await.status, StatusCode::OK, "unlocked");
    }

    #[tokio::test]
    async fn passkeys_are_renamed_and_removed_by_their_owner_only() {
        let t = TestApp::with(|c| c.accounts.registration_open = true).await;
        t.register_sam().await;
        register(&t, "MacBook").await;
        let uuid = t.visit("/account").await.json()["props"]["passkeys"][0]["uuid"].as_str().expect("uuid").to_owned();
        t.request("PATCH", &format!("/account/passkeys/{uuid}"), Some(json!({ "name": " Work key " }))).await;
        assert_eq!(t.visit("/account").await.json()["props"]["passkeys"][0]["name"], "Work key");

        t.register_eve().await;
        t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
        let rename = t.request("PATCH", &format!("/account/passkeys/{uuid}"), Some(json!({ "name": "mine" }))).await;
        assert_eq!(rename.status, StatusCode::NOT_FOUND);
        assert_eq!(t.request("DELETE", &format!("/account/passkeys/{uuid}"), None).await.status, StatusCode::NOT_FOUND);
    }
}
