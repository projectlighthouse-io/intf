//! `intf secrets:reencrypt`: secrets the toolkit sealed are rewritten in Laravel's format and
//! still open to the same value.

mod common;

use common::TestApp;
use domain::{
    alerts::ChannelKind,
    ids::{PoolUuid, UserId},
    store::{AlertStore, NewChannel, PoolStore},
    time::Timestamp,
};
use serde_json::json;
use server::{
    alerts::channels::{ChannelConfig, PURPOSE},
    reencrypt::{Backup, run},
};

#[tokio::test]
async fn toolkit_sealed_channels_are_rewritten_once() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = t
        .laravel
        .scope(async || t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await)
        .await
        .expect("db")
        .expect("pool");

    // Sealed the way the app did before: the toolkit's crypt, with the same APP_KEY.
    use server::config::ExposeSecret;
    let toolkit = crypt::Encrypter::new(crypt::Keys::parse(t.app.cfg.crypt.app_key.expose_secret()).expect("keys"));
    let config = ChannelConfig::Ntfy { url: "https://ntfy.sh/lab".into(), token: Some("tk".into()) };
    let old = toolkit.encrypt(PURPOSE.as_bytes(), &serde_json::to_vec(&config).expect("json")).expect("seal");
    assert_eq!(old[0], 1, "the toolkit's format");
    let channel = NewChannel {
        pool_id: pool.id,
        kind: ChannelKind::Ntfy,
        name: "lab".into(),
        config: old,
        created_by: UserId(1),
    };
    let channel = t
        .laravel
        .scope(async || t.app.store.create_alert_channel(channel, Timestamp::now()).await)
        .await
        .expect("channel");

    assert_eq!(run(&t.app, Backup::AlreadyTaken).await.expect("re-encrypt"), 1);
    let stored: Vec<u8> = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT config FROM alert_channels WHERE id = $1").bind(channel.id.0).fetch_one(p).await
    })
    .expect("row");
    assert_ne!(stored[0], 1, "Laravel's format now");
    assert_eq!(ChannelConfig::open(&stored, &*t.app.sealer).expect("opens"), config);
    assert_eq!(run(&t.app, Backup::AlreadyTaken).await.expect("again"), 0, "nothing left to do");
}

#[tokio::test]
async fn toolkit_sealed_totp_secrets_are_rewritten() {
    use identity::Sealer;
    let t = TestApp::new().await;
    t.register_sam().await;
    let user = t.user_id("sam@example.com").await;
    use server::config::ExposeSecret;
    let toolkit = crypt::Encrypter::new(crypt::Keys::parse(t.app.cfg.crypt.app_key.expose_secret()).expect("keys"));
    let purpose = format!("factor2/totp:{user}");
    let old = toolkit.encrypt(purpose.as_bytes(), b"twenty random bytes!").expect("seal");
    store::run!(&t.app.pool, |p| {
        sqlx::query("INSERT INTO totp_secrets (user_id, secret_encrypted, created_at) VALUES ($1, $2, $3)")
            .bind(user)
            .bind(&old)
            .bind(domain::time::Stamp(domain::time::Timestamp(0)))
            .execute(p)
            .await
            .map(drop)
    })
    .expect("row");

    assert_eq!(run(&t.app, Backup::AlreadyTaken).await.expect("re-encrypt"), 1);
    let stored: Vec<u8> = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT secret_encrypted FROM totp_secrets WHERE user_id = $1").bind(user).fetch_one(p).await
    })
    .expect("row");
    assert_ne!(stored[0], 1, "Laravel's format now");
    assert_eq!(t.app.sealer.open(&purpose, &stored).as_deref(), Some(&b"twenty random bytes!"[..]));
    assert_eq!(t.app.sealer.open("factor2/totp:0", &stored), None, "bound to the user");
    assert_eq!(run(&t.app, Backup::AlreadyTaken).await.expect("again"), 0);
}
