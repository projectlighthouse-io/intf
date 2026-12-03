//! Passkeys: real ceremonies against webauthn-rs' software authenticator (`SoftPasskey`),
//! on the migrated `passkeys` table. SQLite in memory; Postgres too when `TEST_DATABASE_URL`
//! is set (a fresh database per test). The `toolkit` tests enroll passkeys through the
//! toolkit's `passkeys` crate on the same database and sign in with them here, and back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// `.into()` for credential ids and user handles: their types depend on webauthn-rs features.
#![allow(clippy::useless_conversion)]

use std::str::FromStr;

use identity::{
    MemorySession, SessionData,
    passkeys::{
        LOGIN, Passkey, PasskeyError, Passkeys, PublicKeyCredential, REGISTER, RequestChallengeResponse, SECOND_FACTOR,
        Url,
    },
};
use serde_json::Value;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    types::Json,
};
use store::{Pool, run};
use uuid::Uuid;
use webauthn_authenticator_rs::{WebauthnAuthenticator, softpasskey::SoftPasskey};
use webauthn_rs_proto::{AllowCredentials, ResidentKeyRequirement};

const ORIGIN: &str = "https://acme.test";

fn origin() -> Url {
    Url::parse(ORIGIN).unwrap()
}

/// A migrated database: Postgres when `TEST_DATABASE_URL` is set, else SQLite in memory.
async fn database() -> Pool {
    let pool = database_at(TOOLKIT_SCHEMA).await;
    migrate(&pool).await;
    pool
}

/// The last migration the toolkit's tables match: the next one (`20261203000001`) stores uuids
/// as text (SQLite) and `created_at` as Laravel timestamps, which the toolkit can't use.
const TOOLKIT_SCHEMA: i64 = 20261130000030;

/// Every migration not run yet.
async fn migrate(pool: &Pool) {
    match pool {
        Pool::Sqlite(p) => sqlx::migrate!("../../migrations").run(p).await.expect("migrate"),
        Pool::Postgres(p) => sqlx::migrate!("../../migrations-pg").run(p).await.expect("migrate"),
    }
}

/// Undo the migrations after `version`, as a rollback to older code would.
async fn undo_to(pool: &Pool, version: i64) {
    match pool {
        Pool::Sqlite(p) => sqlx::migrate!("../../migrations").undo(p, version).await.expect("undo"),
        Pool::Postgres(p) => sqlx::migrate!("../../migrations-pg").undo(p, version).await.expect("undo"),
    }
}

/// [`database`], migrated only up to `version`.
async fn database_at(version: i64) -> Pool {
    if let Some(url) = std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres")) {
        let admin = sqlx::PgPool::connect(&url).await.expect("admin connect");
        let name = format!("intf_t_{}", Uuid::now_v7().simple());
        sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .expect("a fresh database");
        admin.close().await;
        let base = url.rsplit_once('/').map_or(url.as_str(), |(b, _)| b);
        let pool = sqlx::PgPool::connect(&format!("{base}/{name}")).await.expect("connect");
        sqlx::migrate!("../../migrations-pg").run_to(version, &pool).await.expect("migrate");
        return Pool::Postgres(pool);
    }
    // One connection: each in-memory connection is its own database.
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap().foreign_keys(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.expect("connect");
    sqlx::migrate!("../../migrations").run_to(version, &pool).await.expect("migrate");
    Pool::Sqlite(pool)
}

/// A new user's id.
async fn user(pool: &Pool) -> i64 {
    let uuid = domain::ids::UserUuid::new();
    run!(pool, |p| {
        sqlx::query_scalar("INSERT INTO users (uuid, name, email) VALUES ($1, 'Ada', $2) RETURNING id")
            .bind(uuid)
            .bind(format!("{}@acme.test", uuid.0.simple()))
            .fetch_one(p)
            .await
    })
    .unwrap()
}

/// A new user as the toolkit's schema stored one (a raw `Uuid`: a BLOB on SQLite).
async fn toolkit_user(pool: &Pool) -> i64 {
    let uuid = Uuid::now_v7();
    run!(pool, |p| {
        sqlx::query_scalar("INSERT INTO users (uuid, name, email) VALUES ($1, 'Ada', $2) RETURNING id")
            .bind(uuid)
            .bind(format!("{}@acme.test", uuid.simple()))
            .fetch_one(p)
            .await
    })
    .unwrap()
}

async fn setup() -> (Pool, Passkeys) {
    let pool = database().await;
    let pk = Passkeys::new(pool.clone(), ORIGIN, "Acme").unwrap();
    (pool, pk)
}

/// A registered software passkey.
struct Key {
    soft: SoftPasskey,
    passkey: Passkey,
    credential_id: Vec<u8>,
    user_handle: Vec<u8>,
}

/// Register a new software passkey for `user`.
async fn register(pk: &Passkeys, user: i64, name: &str) -> Key {
    let session = MemorySession::default();
    let options = pk.start_registration(&session, user, "ada@acme.test", "Ada").await.unwrap();
    let selection = options.public_key.authenticator_selection.as_ref().unwrap();
    assert_eq!(selection.resident_key, Some(ResidentKeyRequirement::Preferred), "discoverable, for passwordless");
    let user_handle: Vec<u8> = options.public_key.user.id.clone().into();
    let mut soft = SoftPasskey::new(true);
    let answer = soft.do_registration(origin(), options).unwrap();
    let credential_id: Vec<u8> = answer.raw_id.clone().into();
    let passkey = pk.finish_registration(&session, user, name, &answer).await.unwrap();
    Key { soft, passkey, credential_id, user_handle }
}

/// SoftPasskey only signs for credentials in `allowCredentials`; a browser would find a
/// discoverable one on its own.
fn allow(mut options: RequestChallengeResponse, credential_id: &[u8]) -> RequestChallengeResponse {
    options.public_key.allow_credentials.push(AllowCredentials {
        type_: "public-key".into(),
        id: credential_id.to_vec().into(),
        transports: None,
    });
    options
}

/// A passwordless answer from `key`, carrying `user_handle` (SoftPasskey keeps none).
fn login_answer(key: &mut Key, options: RequestChallengeResponse, user_handle: &[u8]) -> PublicKeyCredential {
    let mut answer = key.soft.do_authentication(origin(), allow(options, &key.credential_id)).unwrap();
    answer.response.user_handle = Some(user_handle.to_vec().into());
    answer
}

/// The one stored row for a credential: (id, credential JSON, last_used_at).
async fn row(pool: &Pool, credential_id: &[u8]) -> (i64, Value, Option<i64>) {
    let rows: Vec<(i64, Json<Value>, Option<i64>)> = run!(pool, |p| {
        sqlx::query_as("SELECT id, credential, last_used_at FROM passkeys WHERE credential_id = $1")
            .bind(credential_id)
            .fetch_all(p)
            .await
    })
    .unwrap();
    assert_eq!(rows.len(), 1, "one row per credential");
    let (id, Json(credential), last_used_at) = rows.into_iter().next().unwrap();
    (id, credential, last_used_at)
}

fn counter(credential: &Value) -> u64 {
    credential["cred"]["counter"].as_u64().expect("a counter")
}

#[tokio::test]
async fn registration_is_single_use_and_per_user() {
    let (pool, pk) = setup().await;
    let (ada, bob) = (user(&pool).await, user(&pool).await);
    let mut key = register(&pk, ada, "  MacBook  ").await;
    assert_eq!((key.passkey.name.as_str(), key.passkey.last_used_at), ("MacBook", None), "trimmed, unused");
    assert_eq!(key.passkey.public_id.get_version_num(), 7);
    assert_eq!(Uuid::from_slice(&key.user_handle).unwrap().get_version_num(), 4, "a random handle");

    let session = MemorySession::default();
    let options = pk.start_registration(&session, ada, "ada@acme.test", "Ada").await.unwrap();
    let excluded: Vec<Vec<u8>> =
        options.public_key.exclude_credentials.clone().unwrap().into_iter().map(|c| c.id.into()).collect();
    assert_eq!(excluded, [key.credential_id.clone()], "existing passkeys are excluded");
    let handle: Vec<u8> = options.public_key.user.id.clone().into();
    assert_eq!(handle, key.user_handle, "one handle per user");
    let answer = key.soft.do_registration(origin(), options).unwrap();
    assert!(
        matches!(pk.finish_registration(&session, bob, "x", &answer).await, Err(PasskeyError::NoCeremony)),
        "started for ada"
    );
    assert!(
        matches!(pk.finish_registration(&session, ada, "x", &answer).await, Err(PasskeyError::NoCeremony)),
        "state is gone after one try"
    );

    // A second passkey keeps the user's handle; another user gets their own.
    let second = register(&pk, ada, "Phone").await;
    let other = register(&pk, bob, "Laptop").await;
    assert_eq!(second.user_handle, key.user_handle);
    assert_ne!(other.user_handle, key.user_handle);
    let names: Vec<String> = pk.list(ada).await.unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["Phone", "MacBook"], "newest first");
    assert_eq!(pk.list(ada).await.unwrap()[1], key.passkey);
}

#[tokio::test]
async fn a_credential_registers_once() {
    let (pool, pk) = setup().await;
    let ada = user(&pool).await;
    let session = MemorySession::default();
    let options = pk.start_registration(&session, ada, "ada@acme.test", "Ada").await.unwrap();
    let answer = SoftPasskey::new(true).do_registration(origin(), options).unwrap();
    let state = session.get(REGISTER).unwrap();
    pk.finish_registration(&session, ada, "Key", &answer).await.unwrap();
    // The same answer to the same ceremony, replayed from a copy of the session.
    session.put(REGISTER, state);
    assert!(matches!(
        pk.finish_registration(&session, ada, "Again", &answer).await,
        Err(PasskeyError::AlreadyRegistered)
    ));
    assert_eq!(pk.list(ada).await.unwrap().len(), 1);
}

#[tokio::test]
async fn ceremonies_expire() {
    let (pool, pk) = setup().await;
    let ada = user(&pool).await;
    let mut key = register(&pk, ada, "Key").await;
    let session = MemorySession::default();
    let options = pk.start_login(&session).unwrap();
    let mut state = session.get(LOGIN).unwrap();
    assert!(state["expires_at"].as_i64().unwrap() > 0, "the toolkit's shape: {{state, expires_at}}");
    state["expires_at"] = 1.into();
    session.put(LOGIN, state);
    let handle = key.user_handle.clone();
    let answer = login_answer(&mut key, options, &handle);
    assert!(matches!(pk.finish_login(&session, &answer).await, Err(PasskeyError::NoCeremony)));
    assert!(session.get(LOGIN).is_none(), "removed on read");
}

#[tokio::test]
async fn second_factor() {
    let (pool, pk) = setup().await;
    let (ada, bob) = (user(&pool).await, user(&pool).await);
    let mut key = register(&pk, ada, "Key").await;

    assert!(matches!(pk.start_authentication(&MemorySession::default(), bob).await, Err(PasskeyError::NoPasskeys)));

    let session = MemorySession::default();
    let options = pk.start_authentication(&session, ada).await.unwrap();
    let allowed: Vec<Vec<u8>> = options.public_key.allow_credentials.iter().map(|c| c.id.clone().into()).collect();
    assert_eq!(allowed, [key.credential_id.clone()], "the user's passkeys");
    let answer = key.soft.do_authentication(origin(), options).unwrap();
    assert!(
        matches!(pk.finish_authentication(&session, bob, &answer).await, Err(PasskeyError::NoCeremony)),
        "another user's ceremony"
    );

    let options = pk.start_authentication(&session, ada).await.unwrap();
    assert!(session.get(SECOND_FACTOR).is_some());
    let answer = key.soft.do_authentication(origin(), options).unwrap();
    let used = pk.finish_authentication(&session, ada, &answer).await.unwrap();
    assert_eq!((used.user_id, used.passkey.public_id), (ada, key.passkey.public_id));
    assert!(used.passkey.last_used_at.is_some());
    assert_eq!(pk.list(ada).await.unwrap()[0].last_used_at, used.passkey.last_used_at, "stored");
    assert!(
        matches!(pk.finish_authentication(&session, ada, &answer).await, Err(PasskeyError::NoCeremony)),
        "no replay"
    );

    // An answer to another session's challenge doesn't verify.
    let (s1, s2) = (MemorySession::default(), MemorySession::default());
    let first = pk.start_authentication(&s1, ada).await.unwrap();
    pk.start_authentication(&s2, ada).await.unwrap();
    let answer = key.soft.do_authentication(origin(), first).unwrap();
    assert!(matches!(pk.finish_authentication(&s2, ada, &answer).await, Err(PasskeyError::Rejected(_))));

    // Bob's own ceremony, answered with Ada's passkey: not one of his, so it doesn't verify.
    let mut bobs = register(&pk, bob, "Bob's").await;
    let session = MemorySession::default();
    let mut options = pk.start_authentication(&session, bob).await.unwrap();
    options.public_key.allow_credentials.clear();
    let options = allow(options, &key.credential_id);
    let answer = key.soft.do_authentication(origin(), options).unwrap();
    assert!(matches!(pk.finish_authentication(&session, bob, &answer).await, Err(PasskeyError::Rejected(_))));
    let options = pk.start_authentication(&session, bob).await.unwrap();
    let answer = bobs.soft.do_authentication(origin(), options).unwrap();
    assert_eq!(pk.finish_authentication(&session, bob, &answer).await.unwrap().user_id, bob);
}

#[tokio::test]
async fn passwordless_login() {
    let (pool, pk) = setup().await;
    let ada = user(&pool).await;
    let mut key = register(&pk, ada, "Key").await;
    let handle = key.user_handle.clone();

    let session = MemorySession::default();
    let options = pk.start_login(&session).unwrap();
    assert!(options.public_key.allow_credentials.is_empty(), "no username: the browser picks");
    let answer = login_answer(&mut key, options, &handle);
    let used = pk.finish_login(&session, &answer).await.unwrap();
    assert_eq!((used.user_id, used.passkey.public_id), (ada, key.passkey.public_id));
    assert!(used.passkey.last_used_at.is_some());
    assert!(matches!(pk.finish_login(&session, &answer).await, Err(PasskeyError::NoCeremony)), "no replay");

    // The handle must match the stored credential's.
    let session = MemorySession::default();
    let options = pk.start_login(&session).unwrap();
    let answer = login_answer(&mut key, options, Uuid::new_v4().as_bytes());
    assert!(matches!(pk.finish_login(&session, &answer).await, Err(PasskeyError::UnknownCredential)));

    // A removed passkey no longer signs in.
    assert!(pk.remove(ada, key.passkey.public_id).await.unwrap());
    let session = MemorySession::default();
    let options = pk.start_login(&session).unwrap();
    let answer = login_answer(&mut key, options, &handle);
    assert!(matches!(pk.finish_login(&session, &answer).await, Err(PasskeyError::UnknownCredential)));
}

#[tokio::test]
async fn each_use_updates_the_credential_in_place() {
    let (pool, pk) = setup().await;
    let ada = user(&pool).await;
    let mut key = register(&pk, ada, "Key").await;
    let handle = key.user_handle.clone();
    let (id, credential, last_used_at) = row(&pool, &key.credential_id).await;
    assert_eq!((counter(&credential), last_used_at), (0, None));

    let session = MemorySession::default();
    let answer = key.soft.do_authentication(origin(), pk.start_authentication(&session, ada).await.unwrap()).unwrap();
    pk.finish_authentication(&session, ada, &answer).await.unwrap();
    let (after, credential, last_used_at) = row(&pool, &key.credential_id).await;
    assert_eq!((after, counter(&credential)), (id, 1), "the sign count is stored");
    assert!(last_used_at.is_some());

    let options = pk.start_login(&session).unwrap();
    pk.finish_login(&session, &login_answer(&mut key, options, &handle)).await.unwrap();
    let (_, credential, _) = row(&pool, &key.credential_id).await;
    assert_eq!(counter(&credential), 2);
}

#[tokio::test]
async fn rename_and_remove_are_per_user() {
    let (pool, pk) = setup().await;
    let (ada, bob) = (user(&pool).await, user(&pool).await);
    let key = register(&pk, ada, "Key").await;
    let id = key.passkey.public_id;
    assert!(!pk.rename(bob, id, "Mine").await.unwrap());
    assert!(pk.rename(ada, id, " Work key ").await.unwrap());
    assert!(pk.rename(ada, id, "Work key").await.unwrap(), "the same name still finds it");
    assert_eq!(pk.list(ada).await.unwrap()[0].name, "Work key");
    assert!(!pk.remove(bob, id).await.unwrap());
    assert!(pk.remove(ada, id).await.unwrap());
    assert!(!pk.remove(ada, id).await.unwrap(), "gone");
    assert!(pk.list(ada).await.unwrap().is_empty());
}

#[tokio::test]
async fn delete_all_is_per_user() {
    let (pool, pk) = setup().await;
    let (ada, bob) = (user(&pool).await, user(&pool).await);
    register(&pk, ada, "One").await;
    register(&pk, ada, "Two").await;
    register(&pk, bob, "Bob's").await;
    pk.delete_all(ada).await.unwrap();
    assert!(pk.list(ada).await.unwrap().is_empty());
    assert_eq!(pk.list(bob).await.unwrap().len(), 1, "other users keep theirs");
}

#[tokio::test]
async fn the_app_url_needs_a_host() {
    let pool = Pool::Sqlite(sqlx::SqlitePool::connect_lazy("sqlite::memory:").unwrap());
    assert!(matches!(Passkeys::new(pool.clone(), "not a url", "Acme"), Err(PasskeyError::Config(_))));
    assert!(Passkeys::new(pool, "http://localhost:3000", "Acme").is_ok());
}

/// Passkeys the toolkit enrolled, on the same database.
mod toolkit {
    use super::*;

    /// A software passkey enrolled through the toolkit's `passkeys` crate.
    async fn enroll<S: passkeys::Store>(tk: &passkeys::Passkeys<S>, user: i64) -> Key {
        let session = session::Session::new();
        let options = tk.start_registration(&session, user, "ada@acme.test", "Ada").await.unwrap();
        let mut soft = SoftPasskey::new(true);
        let answer = soft.do_registration(origin(), options).unwrap();
        let added = tk.finish_registration(&session, user, "Toolkit key", &answer).await.unwrap();
        let passkey = Passkey {
            public_id: added.public_id.as_uuid(),
            name: added.name,
            created_at: added.created_at,
            last_used_at: None,
        };
        Key { soft, passkey, credential_id: added.credential_id, user_handle: added.user_handle.as_bytes().to_vec() }
    }

    /// The toolkit enrolls on the schema it knew, the upgrade runs, and the passkey works here.
    async fn signs_in_here<S: passkeys::Store>(pool: &Pool, pk: &Passkeys, tk: &passkeys::Passkeys<S>) {
        let ada = toolkit_user(pool).await;
        let mut key = enroll(tk, ada).await;
        migrate(pool).await;
        let handle = key.user_handle.clone();
        assert_eq!(pk.list(ada).await.unwrap(), [key.passkey.clone()], "listed the same");
        let (id, credential, _) = row(pool, &key.credential_id).await;
        assert_eq!(counter(&credential), 0);

        // Passwordless.
        let session = MemorySession::default();
        let options = pk.start_login(&session).unwrap();
        let used = pk.finish_login(&session, &login_answer(&mut key, options, &handle)).await.unwrap();
        assert_eq!((used.user_id, used.passkey.public_id), (ada, key.passkey.public_id));
        let (after, credential, last_used_at) = row(pool, &key.credential_id).await;
        assert_eq!((after, counter(&credential), last_used_at), (id, 1, used.passkey.last_used_at), "updated in place");

        // Second factor.
        let options = pk.start_authentication(&session, ada).await.unwrap();
        let answer = key.soft.do_authentication(origin(), options).unwrap();
        assert_eq!(pk.finish_authentication(&session, ada, &answer).await.unwrap().user_id, ada);
        let (after, credential, _) = row(pool, &key.credential_id).await;
        assert_eq!((after, counter(&credential)), (id, 2));

        // A second passkey added here keeps the handle the toolkit gave the user.
        let second = register(pk, ada, "Phone").await;
        assert_eq!(second.user_handle, key.user_handle);

        // And the toolkit reads what was written here once the upgrade is undone (a rollback).
        undo_to(pool, TOOLKIT_SCHEMA).await;
        let session = session::Session::new();
        let options = tk.start_authentication(&session, ada).await.unwrap();
        let answer = key.soft.do_authentication(origin(), options).unwrap();
        let used = tk.finish_authentication(&session, None, ada, &answer).await.unwrap();
        assert_eq!(used.public_id.as_uuid(), key.passkey.public_id);
        assert_eq!(counter(&row(pool, &key.credential_id).await.1), 3);
        assert_eq!(tk.passkeys(ada).await.unwrap()[0].name, "Phone");
    }

    #[tokio::test]
    async fn toolkit_passkeys_sign_in_here() {
        let pool = database_at(TOOLKIT_SCHEMA).await;
        let pk = Passkeys::new(pool.clone(), ORIGIN, "Acme").unwrap();
        match &pool {
            Pool::Sqlite(p) => {
                let tk = passkeys::Passkeys::new(passkeys::SqliteStore::new(p.clone()), ORIGIN, "Acme").unwrap();
                signs_in_here(&pool, &pk, &tk).await;
            }
            Pool::Postgres(p) => {
                let tk = passkeys::Passkeys::new(passkeys::PostgresStore::new(p.clone()), ORIGIN, "Acme").unwrap();
                signs_in_here(&pool, &pk, &tk).await;
            }
        }
    }
}
