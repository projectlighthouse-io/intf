//! A migrated database with one user and one team, for store tests, inside a Laravel
//! application whose default connection is that database (so models work in the tests).
//!
//! A test names its application with `#[laravel::test(app = common::memory_app)]` (or
//! `file_app`, for the concurrency tests) and opens the database in its body with
//! [`memory`] (or [`file`]). The body runs inside the application; tasks it starts must
//! use `laravel::task::spawn` to stay inside it.
#![allow(dead_code)] // each test file uses a different part

mod stale_databases;

use std::{
    future::Future,
    path::PathBuf,
    str::FromStr,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use domain::{
    ids::{TeamId, TeamUuid, UserId, UserUuid},
    machines::{MachineKind, NewMachine},
    pools::{NewPool, PoolNetwork, PoolSettings},
    time::Timestamp,
    types::{Slug, WgPublicKey},
};
use laravel::{
    Application,
    config::{Env, database::ConnectionConfig},
};
use sqlx::{
    postgres::PgConnectOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use store::{Pool, SqlStore, run};

/// A fixed "now" so tests don't depend on the clock.
pub const NOW: Timestamp = Timestamp(1_800_000_000);

/// The name of the test's connection: the application's default.
const CONNECTION: &str = "test";

pub struct Db {
    pub store: SqlStore,
    pub pool: Pool,
    pub user: UserId,
    pub team: TeamId,
    /// Removed on drop.
    file: Option<PathBuf>,
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Some(f) = &self.file {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", f.display()));
            }
        }
    }
}

/// What the application's connection points at, for [`memory`] and [`file`] to open.
#[derive(Clone)]
enum Target {
    /// SQLite in memory: one connection (each in-memory connection is its own database).
    Memory,
    /// A SQLite file with several connections.
    File(PathBuf),
    /// A Postgres database that doesn't exist yet: `admin` is the server's URL, `name` the
    /// database to create.
    Postgres { admin: String, name: String },
}

/// `TEST_DATABASE_URL=postgres://…` runs the suite on Postgres (a fresh database per test);
/// otherwise SQLite.
pub fn postgres_url() -> Option<String> {
    std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres"))
}

/// The application for a test that opens its database with [`memory`].
pub fn memory_app() -> Application {
    if let Some(url) = postgres_url() {
        return postgres_app(&url, 2);
    }
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").expect("url").foreign_keys(true);
    application(Target::Memory, ConnectionConfig::sqlite(opts), 1)
}

/// The application for a test that opens its database with [`file`]: several connections,
/// for concurrency tests.
pub fn file_app() -> Application {
    if let Some(url) = postgres_url() {
        return postgres_app(&url, 8);
    }
    let path = std::env::temp_dir().join(format!("intf-store-{}.db", uuid::Uuid::now_v7().simple()));
    let opts = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(10));
    application(Target::File(path), ConnectionConfig::sqlite(opts), 8)
}

/// A fresh Postgres database named `intf_t_…` (`make test-pg` drops old ones first). Laravel
/// connects lazily, so [`open`] creates it before the first query.
fn postgres_app(url: &str, max: u32) -> Application {
    let name = format!("intf_t_{}", uuid::Uuid::now_v7().simple());
    let base = url.rsplit_once('/').map_or(url, |(b, _)| b);
    // In UTC, as `intf::database` connects: Laravel's timestamps assume it.
    let opts = PgConnectOptions::from_str(&format!("{base}/{name}")).expect("url").options([("timezone", "UTC")]);
    application(Target::Postgres { admin: url.to_owned(), name }, ConnectionConfig::postgres(opts), max)
}

/// Built like `intf::app` builds the app's: our connection as Laravel's default, with
/// no idle timeout or lifetime (an in-memory database lives as long as its connection).
fn application(target: Target, mut connection: ConnectionConfig, max: u32) -> Application {
    connection.max_connections = max;
    connection.idle_timeout = None;
    connection.max_lifetime = None;
    Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "testing"), ("APP_NAME", "intf store tests")]))
        .with_config(move |config, _| {
            config.database.default = CONNECTION.to_owned();
            config.database.add_connection(CONNECTION, connection);
        })
        .with_services(move |app| {
            app.instance(target);
        })
        .create()
}

/// The test's database, in memory on SQLite. Needs [`memory_app`].
pub async fn memory() -> Db {
    open().await
}

/// The test's database in a temp file with several connections. Needs [`file_app`]; `_name`
/// is only a label now (the file's name is unique per test).
pub async fn file(_name: &str) -> Db {
    open().await
}

/// Create (Postgres) and migrate the application's database, and seed it.
async fn open() -> Db {
    let (pool, file) = create().await;
    migrate(&pool).await;
    seed(pool, file).await
}

/// The test's database (needs [`memory_app`]), built by the legacy sqlx migrations
/// (`database/legacy`) only up to `version` and empty: for upgrade tests, which write rows the
/// way older code did and then [`migrate`].
pub async fn memory_at(version: i64) -> Pool {
    let (pool, _) = create().await;
    match &pool {
        Pool::Sqlite(p) => store::schema::LEGACY_SQLITE.run_to(version, p).await,
        Pool::Postgres(p) => store::schema::LEGACY_POSTGRES.run_to(version, p).await,
    }
    .expect("legacy migrate");
    pool
}

/// The app's migrations (`database/migrations`), compiled here as the app compiles them.
pub fn migrations() -> laravel::db::Migrations {
    laravel::db::migrations!("../../database/migrations")
}

/// Run every migration not run yet, as `intf migrate` does: on a legacy database, the legacy
/// migrations it's missing first.
pub async fn migrate(pool: &Pool) {
    store::schema::migrate(pool, &migrations(), |_| {}).await.expect("migrate");
}

/// Create (Postgres) the application's database and open the pool Laravel holds for it.
async fn create() -> (Pool, Option<PathBuf>) {
    let target = (*laravel::resolve::<Target>().await.expect("a test application from common::*_app")).clone();
    let file = match &target {
        Target::Postgres { admin, name } => {
            let admin = sqlx::PgPool::connect(admin).await.expect("admin connect");
            stale_databases::drop_stale(&admin).await;
            sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}")))
                .execute(&admin)
                .await
                .expect("a fresh database");
            admin.close().await;
            None
        }
        Target::File(path) => Some(path.clone()),
        Target::Memory => None,
    };
    (laravel_pool(&target).await, file)
}

/// The pool Laravel opened for the test's connection: the one the store and models share.
async fn laravel_pool(target: &Target) -> Pool {
    if matches!(target, Target::Postgres { .. }) {
        let conn = laravel::db::connection_for::<sqlx::Postgres>(CONNECTION).expect("connection");
        return Pool::Postgres(conn.native_pool().await.expect("pool"));
    }
    let conn = laravel::db::connection_for::<sqlx::Sqlite>(CONNECTION).expect("connection");
    Pool::Sqlite(conn.native_pool().await.expect("pool"))
}

/// One user and one team.
async fn seed(pool: Pool, file: Option<PathBuf>) -> Db {
    let user = run!(&pool, |p| {
        sqlx::query_scalar("INSERT INTO users (uuid, name, email) VALUES ($1, 'Sam', 'sam@example.com') RETURNING id")
            .bind(UserUuid::new())
            .fetch_one(p)
            .await
    })
    .map(UserId)
    .expect("user");
    let team = new_team(&pool).await;
    Db { store: SqlStore::new(pool.clone()), pool, user, team, file }
}

/// Another team, with the default mesh range.
pub async fn new_team(pool: &Pool) -> TeamId {
    run!(pool, |p| {
        sqlx::query_scalar("INSERT INTO teams (uuid, name) VALUES ($1, 'Lab') RETURNING id")
            .bind(TeamUuid::new())
            .fetch_one(p)
            .await
    })
    .map(TeamId)
    .expect("team")
}

pub fn settings(name: &str) -> PoolSettings {
    PoolSettings {
        name: name.into(),
        slug: slug(name),
        description: Some("lab".into()),
        wg_port: domain::types::Port(51821),
        keepalive_secs: domain::types::Secs(15),
        log_retention_days: 14,
    }
}

pub fn slug(s: &str) -> Slug {
    s.parse().expect("slug")
}

pub fn new_pool(team: TeamId, name: &str) -> NewPool {
    NewPool {
        team_id: team,
        name: name.into(),
        slug: slug(name),
        description: None,
        network: PoolNetwork::Next { prefix_len: 24 },
    }
}

/// A distinct, valid WireGuard key per `n`.
pub fn key(n: u8) -> WgPublicKey {
    let mut s = format!("{n:0>42}");
    s.push_str("A=");
    s.parse().expect("key")
}

pub fn new_machine(pool: domain::ids::PoolId, name: &str, n: u8) -> NewMachine {
    NewMachine {
        pool_id: pool,
        name: slug(name),
        kind: MachineKind::Linux,
        wg_public_key: key(n),
        created_by: None,
        labels: vec![],
    }
}

/// SQL statements sent to the database, counted at the sqlx level (its `sqlx::query` log
/// events), so raw sqlx queries and Laravel's (models, the query builder) count alike.
/// Laravel's own `db::listen` only sees Laravel's queries, not native sqlx ones.
static STATEMENTS: AtomicUsize = AtomicUsize::new(0);

/// Every SQL statement `work` sends, as `(result, count)`.
///
/// The counter is process-wide (SQLite runs statements on its own worker thread), so only a
/// test binary that counts one call at a time, with nothing else running, gets exact numbers:
/// `tests/query_counts.rs`.
pub async fn count<T>(work: impl Future<Output = T>) -> (T, usize) {
    install_counter();
    let before = STATEMENTS.load(Ordering::SeqCst);
    let out = work.await;
    (out, STATEMENTS.load(Ordering::SeqCst) - before)
}

fn install_counter() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        use tracing_subscriber::layer::SubscriberExt;
        let subscriber = tracing_subscriber::registry().with(Statements);
        tracing::subscriber::set_global_default(subscriber).expect("no other tracing subscriber in store tests");
    });
}

/// Counts `sqlx::query` events: one per statement.
struct Statements;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" && !is_type_lookup(event) {
            STATEMENTS.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Whether `event` is sqlx resolving a Postgres type it doesn't know (`CITEXT`, `tsvector`):
/// once per connection and type, so not part of what a method sends per call.
fn is_type_lookup(event: &tracing::Event<'_>) -> bool {
    struct Sql(bool);
    impl tracing::field::Visit for Sql {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "db.statement" || field.name() == "summary" {
                self.0 |= format!("{value:?}").contains("pg_type.oid");
            }
        }
    }
    let mut sql = Sql(false);
    event.record(&mut sql);
    sql.0
}
