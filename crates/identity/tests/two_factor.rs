#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Two-factor sign-in on the real migrations: SQLite always, Postgres too when
//! `TEST_DATABASE_URL` is set (a fresh database per test). Ported from the toolkit
//! `factor2` crate's flow and store tests, plus rows and cookies `factor2` itself wrote.

use std::{
    net::IpAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use identity::{
    MemorySession, Sealer, SessionData, legacy,
    two_factor::{Code, Config, Error, PENDING_KEY, Status, TRUST_COOKIE, TwoFactor},
};
use sqlx::sqlite::SqlitePoolOptions;
use store::{Pool, run};
use totp_rs::{Algorithm, Secret, TOTP};

/// Seals like the toolkit's `crypt` (what the rows factor2 wrote hold) and opens through
/// [`legacy::Keys::open`], as the app's sealer falls back to.
struct ToolkitSealer {
    crypt: crypt::Encrypter,
    keys: legacy::Keys,
}

impl ToolkitSealer {
    fn new(key: &str) -> Arc<Self> {
        Arc::new(Self {
            crypt: crypt::Encrypter::new(crypt::Keys::parse(key).unwrap()),
            keys: legacy::Keys::parse(key).unwrap(),
        })
    }
}

impl Sealer for ToolkitSealer {
    fn seal(&self, purpose: &str, plain: &[u8]) -> Result<Vec<u8>, identity::Error> {
        self.crypt.encrypt(purpose.as_bytes(), plain).map_err(|_| identity::Error::Crypto)
    }

    fn open(&self, purpose: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        self.keys.open(purpose.as_bytes(), sealed)
    }
}

/// A migrated database with two users.
struct Db {
    pool: Pool,
    ada: i64,
    bob: i64,
}

/// The last migration the toolkit's tables match: the next one (`20261203000001`) stores uuids
/// as text (SQLite) and `created_at` as Laravel timestamps, which factor2 can't use.
const TOOLKIT_SCHEMA: i64 = 20261130000030;

/// A user, with its uuid as the schema at `migrated` stores it: text (or `UUID`) once
/// migrated fully, a raw `Uuid` (a BLOB on SQLite) on the toolkit's schema.
async fn add_user(pool: &Pool, email: &str, migrated: Option<i64>) -> i64 {
    run!(pool, |p| {
        let insert = sqlx::query_scalar("INSERT INTO users (uuid, email) VALUES ($1, $2) RETURNING id");
        match migrated {
            None => insert.bind(domain::ids::UserUuid::new()),
            Some(_) => insert.bind(uuid::Uuid::now_v7()),
        }
        .bind(email)
        .fetch_one(p)
        .await
    })
    .unwrap()
}

async fn seeded(pool: Pool, migrated: Option<i64>) -> Db {
    let ada = add_user(&pool, "ada@example.com", migrated).await;
    let bob = add_user(&pool, "bob@example.com", migrated).await;
    Db { pool, ada, bob }
}

async fn sqlite() -> Db {
    sqlite_at(None).await
}

/// SQLite in memory, migrated fully (`None`) or up to a version.
async fn sqlite_at(version: Option<i64>) -> Db {
    // One connection: each in-memory connection is its own database.
    let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    let migrator = sqlx::migrate!("../../migrations");
    match version {
        None => migrator.run(&pool).await.unwrap(),
        Some(v) => migrator.run_to(v, &pool).await.unwrap(),
    }
    seeded(Pool::Sqlite(pool), version).await
}

async fn postgres() -> Option<Db> {
    postgres_at(None).await
}

/// Every migration not run yet.
async fn migrate(pool: &Pool) {
    match pool {
        Pool::Sqlite(p) => sqlx::migrate!("../../migrations").run(p).await.unwrap(),
        Pool::Postgres(p) => sqlx::migrate!("../../migrations-pg").run(p).await.unwrap(),
    }
}

/// A fresh Postgres database, when `TEST_DATABASE_URL` points at a server.
async fn postgres_at(version: Option<i64>) -> Option<Db> {
    let url = std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres"))?;
    let admin = sqlx::PgPool::connect(&url).await.expect("admin connect");
    let name = format!("intf_t_{}", uuid::Uuid::now_v7().simple());
    sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    admin.close().await;
    let base = url.rsplit_once('/').map_or(url.as_str(), |(b, _)| b);
    let pool = sqlx::PgPool::connect(&format!("{base}/{name}")).await.unwrap();
    let migrator = sqlx::migrate!("../../migrations-pg");
    match version {
        None => migrator.run(&pool).await.unwrap(),
        Some(v) => migrator.run_to(v, &pool).await.unwrap(),
    }
    Some(seeded(Pool::Postgres(pool), version).await)
}

/// Every database to run on.
async fn databases() -> Vec<Db> {
    let mut dbs = vec![sqlite().await];
    dbs.extend(postgres().await);
    dbs
}

fn two_factor(db: &Db, key: &str) -> TwoFactor {
    TwoFactor::new(db.pool.clone(), ToolkitSealer::new(key), "Acme Inc")
        .legacy_cookies(legacy::Keys::parse(key).unwrap())
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

/// The code for `offset` steps from now, from the base32 secret the setup showed.
fn code(secret: &str, offset: i64) -> String {
    let totp = TOTP::new(Algorithm::SHA1, 6, 1, 30, Secret::Encoded(secret.into()).to_bytes().unwrap()).unwrap();
    totp.generate(u64::try_from(i64::try_from(unix()).unwrap() + offset * 30).unwrap())
}

/// A six-digit code that is valid for no step in the window.
fn wrong(secret: &str) -> String {
    let valid: Vec<String> = (-1..=1).map(|o| code(secret, o)).collect();
    (0..1000).map(|n| format!("{n:06}")).find(|c| !valid.contains(c)).unwrap()
}

/// Codes from `code` must stay in the ±1 window for the whole test: start well inside a
/// 30 s step.
async fn away_from_step_edge() {
    while unix() % 30 > 20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

const IP: Option<IpAddr> = Some(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST));

#[tokio::test]
async fn second_factor_guards_the_login() {
    away_from_step_edge().await;
    for db in databases().await {
        let tf = two_factor(&db, &crypt::Keys::generate());
        let ada = db.ada;
        let session = MemorySession::default();

        // Enrol: the setup is stable until confirmed; a wrong code doesn't confirm.
        assert!(matches!(tf.confirm(ada, "123456").await, Err(Error::NotEnabled)), "nothing set up");
        let setup = tf.setup(ada, "ada@example.com").await.unwrap();
        assert!(setup.uri.starts_with("otpauth://totp/Acme%20Inc:ada%40example%2Ecom?secret="), "{}", setup.uri);
        assert!(
            setup
                .uri
                .ends_with(&format!("?secret={}&issuer=Acme%20Inc&algorithm=SHA1&digits=6&period=30", setup.secret)),
            "{}",
            setup.uri
        );
        assert_eq!(setup.secret.len(), 32, "20 bytes in base32");
        assert!(setup.qr_svg.contains("<svg"));
        assert_eq!(tf.setup(ada, "ada@example.com").await.unwrap(), setup, "the same secret on reload");
        assert!(!tf.enabled(ada).await.unwrap(), "unconfirmed: logins don't ask yet");
        assert_eq!(tf.status(ada).await.unwrap(), Status { enabled: false, confirming: true, backup_codes_left: 0 });
        assert!(matches!(tf.confirm(ada, &wrong(&setup.secret)).await, Err(Error::InvalidCode)));
        let backup = tf.confirm(ada, &code(&setup.secret, -1)).await.unwrap();
        assert_eq!(backup.len(), 10);
        assert!(backup.iter().all(|c| c.len() == 21 && c.as_bytes()[10] == b'-'), "{backup:?}");
        assert!(matches!(tf.setup(ada, "ada@example.com").await, Err(Error::AlreadyEnabled)));
        assert!(matches!(tf.confirm(ada, &code(&setup.secret, 0)).await, Err(Error::AlreadyEnabled)));
        assert_eq!(tf.status(ada).await.unwrap(), Status { enabled: true, confirming: false, backup_codes_left: 10 });

        // Nothing pending: no code counts.
        assert!(matches!(tf.challenge(&session, Code::Totp(&code(&setup.secret, 0))).await, Err(Error::NoPending)));

        // Wrong codes leave the pending login.
        tf.begin(&session, ada, true);
        assert_eq!(tf.pending(&session).map(|p| (p.user_id, p.remember)), Some((ada, true)));
        assert!(matches!(tf.challenge(&session, Code::Totp(&wrong(&setup.secret))).await, Err(Error::InvalidCode)));
        assert!(matches!(tf.challenge(&session, Code::Totp("12345")).await, Err(Error::InvalidCode)));
        assert!(
            matches!(tf.challenge(&session, Code::Totp(&code(&setup.secret, -1))).await, Err(Error::InvalidCode)),
            "the confirming code's step is used"
        );
        assert!(tf.pending(&session).is_some());

        // The right code (spaces allowed) passes once.
        let spaced = code(&setup.secret, 0).chars().flat_map(|c| [c, ' ']).collect::<String>();
        let passed = tf.challenge(&session, Code::Totp(&spaced)).await.unwrap();
        assert_eq!((passed.user_id, passed.remember, passed.backup_codes_left), (ada, true, None));
        assert!(tf.pending(&session).is_none());
        assert!(
            matches!(tf.challenge(&session, Code::Totp(&code(&setup.secret, 1))).await, Err(Error::NoPending)),
            "nothing waits any more"
        );

        // A replayed code fails; the next step passes.
        tf.begin(&session, ada, false);
        assert!(
            matches!(tf.challenge(&session, Code::Totp(&code(&setup.secret, 0))).await, Err(Error::InvalidCode)),
            "same code twice"
        );
        assert!(tf.challenge(&session, Code::Totp(&code(&setup.secret, 1))).await.is_ok(), "next step, in the window");

        // Backup codes work once, in any case.
        tf.begin(&session, ada, false);
        let passed = tf.challenge(&session, Code::Backup(&backup[0].to_uppercase())).await.unwrap();
        assert_eq!(passed.backup_codes_left, Some(9));
        assert_eq!(tf.status(ada).await.unwrap().backup_codes_left, 9);
        tf.begin(&session, ada, false);
        assert!(matches!(tf.challenge(&session, Code::Backup(&backup[0])).await, Err(Error::InvalidCode)), "used up");
        assert!(matches!(tf.challenge(&session, Code::Backup("nope")).await, Err(Error::InvalidCode)));

        // Another user's codes don't count.
        let bob_setup = tf.setup(db.bob, "bob@example.com").await.unwrap();
        let bob_backup = tf.confirm(db.bob, &code(&bob_setup.secret, 0)).await.unwrap();
        assert!(matches!(tf.challenge(&session, Code::Backup(&bob_backup[0])).await, Err(Error::InvalidCode)));

        // Regenerating replaces the codes.
        let fresh = tf.regenerate_backup_codes(ada).await.unwrap();
        assert!(
            matches!(tf.challenge(&session, Code::Backup(&backup[2])).await, Err(Error::InvalidCode)),
            "old codes stop working"
        );
        assert!(tf.challenge(&session, Code::Backup(&fresh[0])).await.is_ok());
        assert_eq!(tf.backup_codes_left(ada).await.unwrap(), 9);

        // Disabling removes it all.
        let cookie = tf.trust(ada, Some("Firefox"), IP).await.unwrap();
        tf.disable(ada).await.unwrap();
        assert!(!tf.enabled(ada).await.unwrap());
        assert!(!tf.check(ada, &cookie).await.unwrap());
        assert!(tf.devices(ada).await.unwrap().is_empty());
        assert_eq!(tf.status(ada).await.unwrap(), Status { enabled: false, confirming: false, backup_codes_left: 0 });
        assert_eq!(tf.backup_codes_left(ada).await.unwrap(), 0);
        assert!(matches!(tf.regenerate_backup_codes(ada).await, Err(Error::NotEnabled)));
        assert_ne!(tf.setup(ada, "ada@example.com").await.unwrap().secret, setup.secret, "a new secret");
        assert!(tf.enabled(db.bob).await.unwrap(), "bob's untouched");
    }
}

#[tokio::test]
async fn secrets_are_sealed_for_their_user() {
    for db in databases().await {
        let key = crypt::Keys::generate();
        let tf = two_factor(&db, &key);
        let setup = tf.setup(db.ada, "ada").await.unwrap();
        let sealed: Vec<u8> = run!(&db.pool, |p| {
            sqlx::query_scalar("SELECT secret_encrypted FROM totp_secrets WHERE user_id = $1")
                .bind(db.ada)
                .fetch_one(p)
                .await
        })
        .unwrap();
        let keys = legacy::Keys::parse(&key).unwrap();
        let plain = keys.open(format!("factor2/totp:{}", db.ada).as_bytes(), &sealed).unwrap();
        assert_eq!(plain, Secret::Encoded(setup.secret).to_bytes().unwrap());
        assert_eq!(keys.open(format!("factor2/totp:{}", db.bob).as_bytes(), &sealed), None, "another user's purpose");

        // A secret that doesn't open is an error, not a wrong code.
        let other = two_factor(&db, &crypt::Keys::generate());
        assert!(matches!(other.setup(db.ada, "ada").await, Err(Error::Other(identity::Error::Crypto))));
    }
}

#[tokio::test]
async fn trusted_browsers() {
    for db in databases().await {
        let tf = two_factor(&db, &crypt::Keys::generate());
        let (ada, bob) = (db.ada, db.bob);
        let long_agent = "x".repeat(600);
        let first = tf.trust(ada, Some(&long_agent), IP).await.unwrap();
        let second = tf.trust(ada, Some("Firefox"), None).await.unwrap();
        assert!(first.starts_with(&format!("{ada}:")), "{first}");

        let devices = tf.devices(ada).await.unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].user_agent.as_deref(), Some("Firefox"), "newest first");
        assert_eq!(devices[1].user_agent.as_ref().map(String::len), Some(512), "user agent cut to 512");
        assert_eq!(devices[1].ip.as_deref(), Some("::1"));
        assert_eq!(devices[0].ip, None);
        assert_eq!(devices[1].expires_at - devices[1].created_at, 30 * 86_400);
        assert!(devices.iter().all(|d| d.last_used_at.is_none()));
        let json = serde_json::to_value(&devices[0]).unwrap();
        assert!(json.get("id").is_none() && json.get("user_id").is_none(), "{json}");
        assert_eq!(json["uuid"], devices[0].uuid.to_string());

        // The cookie passes for its user only, and marks the device used.
        assert!(tf.check(ada, &first).await.unwrap());
        assert!(tf.devices(ada).await.unwrap()[1].last_used_at.is_some());
        assert!(!tf.check(bob, &first).await.unwrap(), "another user's cookie");
        let token = first.split_once(':').unwrap().1;
        assert!(!tf.check(bob, &format!("{bob}:{token}")).await.unwrap(), "a token of another user's device");
        for forged in ["", "forged", ":", &format!("{ada}:"), &format!("{ada}:forged"), "x:y"] {
            assert!(!tf.check(ada, forged).await.unwrap(), "{forged:?}");
        }

        // Expired devices don't count.
        run!(&db.pool, |p| {
            sqlx::query("UPDATE trusted_devices SET expires_at = $1 WHERE uuid = $2")
                .bind(i64::try_from(unix()).unwrap())
                .bind(domain::ids::StoredUuid(devices[0].uuid))
                .execute(p)
                .await
                .map(drop)
        })
        .unwrap();
        assert!(!tf.check(ada, &second).await.unwrap(), "expired");

        // Revoking: only the owner can.
        assert!(!tf.revoke(bob, devices[1].uuid).await.unwrap(), "not theirs");
        assert!(tf.check(ada, &first).await.unwrap());
        assert!(tf.revoke(ada, devices[1].uuid).await.unwrap());
        assert!(!tf.revoke(ada, devices[1].uuid).await.unwrap(), "gone");
        assert!(!tf.check(ada, &first).await.unwrap(), "revoked");
        assert_eq!(tf.devices(ada).await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn trust_lasts_as_configured() {
    let db = sqlite().await;
    let cfg = Config { trust_for: Duration::from_secs(3600), ..Config::default() };
    let tf = two_factor(&db, &crypt::Keys::generate()).config(cfg.clone());
    assert_eq!(tf.settings(), &cfg);
    tf.trust(db.ada, None, None).await.unwrap();
    let d = &tf.devices(db.ada).await.unwrap()[0];
    assert_eq!(d.expires_at - d.created_at, 3600);
}

#[tokio::test]
async fn a_pending_login_expires() {
    let db = sqlite().await;
    let tf = two_factor(&db, &crypt::Keys::generate());
    let setup = tf.setup(db.ada, "ada").await.unwrap();
    let backup = tf.confirm(db.ada, &code(&setup.secret, 0)).await.unwrap();
    let session = MemorySession::default();
    assert!(matches!(tf.challenge(&session, Code::Backup(&backup[0])).await, Err(Error::NoPending)), "no password");

    tf.begin(&session, db.ada, false);
    let pending = tf.pending(&session).unwrap();
    let now = i64::try_from(unix()).unwrap();
    assert!((now + 299..=now + 300).contains(&pending.expires_at), "five minutes");
    assert_eq!(
        session.get(PENDING_KEY).unwrap(),
        serde_json::json!({ "user_id": db.ada, "remember": false, "expires_at": pending.expires_at })
    );

    // As it stands after five minutes.
    session.put(PENDING_KEY, serde_json::json!({ "user_id": db.ada, "remember": false, "expires_at": now }));
    assert!(matches!(tf.challenge(&session, Code::Backup(&backup[0])).await, Err(Error::NoPending)), "expired");
    assert!(session.get(PENDING_KEY).is_none(), "and gone");
    assert_eq!(tf.backup_codes_left(db.ada).await.unwrap(), 10, "the code wasn't spent");

    session.put(PENDING_KEY, serde_json::json!({ "user_id": db.ada, "remember": false, "expires_at": now }));
    assert!(matches!(tf.pass(&session), Err(Error::NoPending)));
    session.put(PENDING_KEY, serde_json::json!("garbage"));
    assert!(tf.pending(&session).is_none());

    // A shorter wait, configured.
    let short = tf.clone().config(Config { pending_for: Duration::from_secs(60), ..Config::default() });
    short.begin(&session, db.ada, false);
    assert!(short.pending(&session).unwrap().expires_at <= now + 61);
}

#[tokio::test]
async fn pass_finishes_the_pending_login_once() {
    let db = sqlite().await;
    let tf = two_factor(&db, &crypt::Keys::generate());
    let session = MemorySession::default();
    assert!(matches!(tf.pass(&session), Err(Error::NoPending)));
    tf.begin(&session, db.ada, true);
    let passed = tf.pass(&session).unwrap();
    assert_eq!((passed.user_id, passed.remember, passed.backup_codes_left), (db.ada, true, None));
    assert_eq!(tf.pending(&session), None);
    assert!(matches!(tf.pass(&session), Err(Error::NoPending)));
}

/// Two-factor as the toolkit left it: rows and a cookie `factor2` wrote.
struct Written {
    secret: String,
    backup: Vec<String>,
    cookie: String,
}

async fn toolkit_writes<S: factor2::Store>(store: S, key: &str, user: i64) -> Written {
    let tk = factor2::TwoFactor::new(
        store,
        crypt::Encrypter::new(crypt::Keys::parse(key).unwrap()),
        securecookie::Codec::new(securecookie::Keys::parse(key).unwrap()),
        "Acme Inc",
    );
    let setup = tk.setup(user, "ada@example.com").await.unwrap();
    let backup = tk.confirm(user, &code(&setup.secret, -1)).await.unwrap();
    let device = factor2::Device { trust_cookie: None, user_agent: Some("Firefox".into()) };
    let set_cookie = tk.trust(user, &device, IP).await.unwrap();
    let cookie = set_cookie.split(';').next().unwrap().strip_prefix(&format!("{TRUST_COOKIE}=")).unwrap().to_owned();
    Written { secret: setup.secret, backup, cookie }
}

#[tokio::test]
async fn reads_what_factor2_wrote() {
    away_from_step_edge().await;
    let mut dbs = vec![sqlite_at(Some(TOOLKIT_SCHEMA)).await];
    dbs.extend(postgres_at(Some(TOOLKIT_SCHEMA)).await);
    for db in dbs {
        // factor2 writes on the schema it knew, then the upgrade runs, then we read.
        let key = crypt::Keys::generate();
        let written = match &db.pool {
            Pool::Sqlite(p) => toolkit_writes(factor2::SqliteStore::new(p.clone()), &key, db.ada).await,
            Pool::Postgres(p) => toolkit_writes(factor2::PostgresStore::new(p.clone()), &key, db.ada).await,
        };
        migrate(&db.pool).await;
        let tf = two_factor(&db, &key);
        let session = MemorySession::default();

        assert_eq!(
            tf.status(db.ada).await.unwrap(),
            Status { enabled: true, confirming: false, backup_codes_left: 10 }
        );

        // The secret opens; the step factor2 recorded still counts.
        tf.begin(&session, db.ada, false);
        assert!(matches!(
            tf.challenge(&session, Code::Totp(&code(&written.secret, -1))).await,
            Err(Error::InvalidCode)
        ));
        assert!(tf.challenge(&session, Code::Totp(&code(&written.secret, 0))).await.is_ok());

        // A backup code from the toolkit works once.
        tf.begin(&session, db.ada, false);
        assert_eq!(tf.challenge(&session, Code::Backup(&written.backup[0])).await.unwrap().backup_codes_left, Some(9));
        tf.begin(&session, db.ada, false);
        assert!(matches!(tf.challenge(&session, Code::Backup(&written.backup[0])).await, Err(Error::InvalidCode)));

        // The signed cookie still in the browser passes, for its user only.
        assert!(tf.check(db.ada, &written.cookie).await.unwrap());
        assert!(!tf.check(db.bob, &written.cookie).await.unwrap());
        let devices = tf.devices(db.ada).await.unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!((devices[0].user_agent.as_deref(), devices[0].ip.as_deref()), (Some("Firefox"), Some("::1")));
        assert!(devices[0].last_used_at.is_some());

        // Not without the toolkit's keys, nor with others.
        let without = TwoFactor::new(db.pool.clone(), ToolkitSealer::new(&key), "Acme Inc");
        assert!(!without.check(db.ada, &written.cookie).await.unwrap());
        let other_key = crypt::Keys::generate();
        let other = two_factor(&db, &other_key);
        assert!(!other.check(db.ada, &written.cookie).await.unwrap());

        assert!(tf.revoke(db.ada, devices[0].uuid).await.unwrap());
        assert!(!tf.check(db.ada, &written.cookie).await.unwrap(), "revoked");
    }
}
