//! A migrated database inside a Laravel application whose default connection is that
//! database: `identity` runs on Laravel models, which need an application context.
//!
//! A test names its application with `#[laravel::test(app = common::app)]` (Postgres when
//! `TEST_DATABASE_URL=postgres://…` is set, a fresh database per test; else SQLite) or
//! `common::sqlite_app` (SQLite always, for the toolkit crates that only know SQLite), and
//! opens the database in its body with [`database`] or [`database_at`]. SQLite is a temp file
//! with several connections, not one in-memory connection: Laravel keeps a connection checked
//! out for a moment after each model query, and the tests' own raw SQL would wait for it.
#![allow(dead_code)] // each test file uses a different part

#[path = "../../../store/tests/common/stale_databases.rs"]
mod stale_databases;

use std::{path::PathBuf, str::FromStr, time::Duration};

use laravel::{
    Application,
    config::{Env, database::ConnectionConfig},
};
use sqlx::{
    postgres::PgConnectOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use store::Pool;

/// The name of the test's connection: the application's default.
const CONNECTION: &str = "test";

/// The test's database: Laravel's pool for it. A SQLite file is removed on drop.
pub struct Db {
    pub pool: Pool,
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

/// What the application's connection points at.
#[derive(Clone)]
enum Target {
    /// A SQLite file.
    File(PathBuf),
    /// A Postgres database that doesn't exist yet: `admin` is the server's URL, `name` the
    /// database to create.
    Postgres { admin: String, name: String },
}

fn postgres_url() -> Option<String> {
    std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres"))
}

/// Postgres when `TEST_DATABASE_URL` points at a server, else SQLite.
pub fn app() -> Application {
    match postgres_url() {
        Some(url) => postgres_app(&url),
        None => sqlite_app(),
    }
}

/// SQLite in a temp file, whatever `TEST_DATABASE_URL` says.
pub fn sqlite_app() -> Application {
    let path = std::env::temp_dir().join(format!("intf-identity-{}.db", uuid::Uuid::now_v7().simple()));
    let opts = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(10));
    application(Target::File(path), ConnectionConfig::sqlite(opts))
}

/// A fresh Postgres database named `intf_t_…`, created by [`database_at`] (Laravel connects
/// lazily). In UTC, as the app connects: Laravel's timestamps assume it.
fn postgres_app(url: &str) -> Application {
    let name = format!("intf_t_{}", uuid::Uuid::now_v7().simple());
    let base = url.rsplit_once('/').map_or(url, |(b, _)| b);
    let opts = PgConnectOptions::from_str(&format!("{base}/{name}")).expect("url").options([("timezone", "UTC")]);
    application(Target::Postgres { admin: url.to_owned(), name }, ConnectionConfig::postgres(opts))
}

/// Built like `intf::app` builds the app's: our connection as Laravel's default.
fn application(target: Target, mut connection: ConnectionConfig) -> Application {
    connection.max_connections = 4;
    connection.idle_timeout = None;
    connection.max_lifetime = None;
    Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "testing"), ("APP_NAME", "intf identity tests")]))
        .with_config(move |config, _| {
            config.database.default = CONNECTION.to_owned();
            config.database.add_connection(CONNECTION, connection);
        })
        .with_services(move |app| {
            app.instance(target);
        })
        .create()
}

/// The application's database, migrated fully.
pub async fn database() -> Db {
    database_at(None).await
}

/// The application's database (created, on Postgres), migrated fully (`None`) or only up to a
/// version: for the toolkit tests, which write on the schema the toolkit knew.
pub async fn database_at(version: Option<i64>) -> Db {
    let target = (*laravel::resolve::<Target>().await.expect("a test application from common::*app")).clone();
    let (pool, file) = match target {
        Target::Postgres { admin, name } => {
            let admin = sqlx::PgPool::connect(&admin).await.expect("admin connect");
            stale_databases::drop_stale(&admin).await;
            sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}")))
                .execute(&admin)
                .await
                .expect("a fresh database");
            admin.close().await;
            let conn = laravel::db::connection_for::<sqlx::Postgres>(CONNECTION).expect("connection");
            (Pool::Postgres(conn.native_pool().await.expect("pool")), None)
        }
        Target::File(path) => {
            let conn = laravel::db::connection_for::<sqlx::Sqlite>(CONNECTION).expect("connection");
            (Pool::Sqlite(conn.native_pool().await.expect("pool")), Some(path))
        }
    };
    match (&pool, version) {
        (Pool::Sqlite(p), Some(v)) => store::schema::LEGACY_SQLITE.run_to(v, p).await.expect("legacy migrate"),
        (Pool::Postgres(p), Some(v)) => store::schema::LEGACY_POSTGRES.run_to(v, p).await.expect("legacy migrate"),
        (_, None) => migrate(&pool).await,
    }
    Db { pool, file }
}

/// The application's database built by every legacy sqlx migration (`database/legacy`), as an
/// install from before Laravel's migrations has it: the only kind a rollback ([`undo_to`]) applies to.
pub async fn legacy_database() -> Db {
    database_at(Some(i64::MAX)).await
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

/// Undo the legacy migrations after `version`, as a rollback to older code would. Only a
/// database the legacy migrations built has them to undo.
pub async fn undo_to(pool: &Pool, version: i64) {
    match pool {
        Pool::Sqlite(p) => store::schema::LEGACY_SQLITE.undo(p, version).await.expect("undo"),
        Pool::Postgres(p) => store::schema::LEGACY_POSTGRES.undo(p, version).await.expect("undo"),
    }
}

/// The SQLite pool of a [`sqlite_app`] database.
pub fn sqlite(pool: &Pool) -> sqlx::SqlitePool {
    match pool {
        Pool::Sqlite(p) => p.clone(),
        Pool::Postgres(_) => panic!("a SQLite test runs on common::sqlite_app"),
    }
}
