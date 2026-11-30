//! Opening the database `DATABASE_URL` names: `sqlite://…` or `postgres://…`. Everything
//! above this module gets a [`Pool`] and doesn't ask which one it is.

use std::str::FromStr;

use sqlx::{
    postgres::PgPoolOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use store::Pool;

use crate::{config::DatabaseConfig, error::AppError};

/// Whether `url` names a Postgres database.
pub fn is_postgres(url: &str) -> bool {
    url.starts_with("postgres://") || url.starts_with("postgresql://")
}

/// Open the pool `cfg.url` names.
pub async fn connect(cfg: &DatabaseConfig) -> Result<Pool, AppError> {
    cfg.pool.check().map_err(|e| AppError::Config(e.to_string()))?;
    if is_postgres(&cfg.url) {
        let pool = PgPoolOptions::new()
            .max_connections(cfg.pool.max_connections)
            .min_connections(cfg.pool.min_connections)
            .acquire_timeout(cfg.pool.acquire_timeout)
            .idle_timeout(cfg.pool.idle_timeout)
            .max_lifetime(cfg.pool.max_lifetime)
            .connect(&cfg.url)
            .await?;
        return Ok(Pool::Postgres(pool));
    }
    Ok(Pool::Sqlite(sqlite(cfg).await?))
}

/// SQLite: every connection gets `foreign_keys = ON` (SQLite defaults to off), WAL (readers
/// don't block the writer) and a busy timeout (writers wait instead of failing at once).
/// Creates the database file and its directory if missing.
async fn sqlite(cfg: &DatabaseConfig) -> Result<sqlx::SqlitePool, AppError> {
    let opts = SqliteConnectOptions::from_str(&cfg.url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        // NORMAL is safe with WAL: a power cut can lose the last commits, never corrupt.
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(cfg.busy_timeout);

    if let Some(dir) = opts.get_filename().parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| AppError::Config(format!("database.url: {}: {e}", dir.display())))?;
    }

    Ok(SqlitePoolOptions::new()
        .max_connections(cfg.pool.max_connections)
        .min_connections(cfg.pool.min_connections)
        .acquire_timeout(cfg.pool.acquire_timeout)
        .idle_timeout(cfg.pool.idle_timeout)
        .max_lifetime(cfg.pool.max_lifetime)
        .connect_with(opts)
        .await?)
}

/// While alive, this process owns the SQLite file: SQLite allows one panel per database.
/// Released when dropped or when the process exits (the OS drops the lock).
pub struct Lock(#[allow(dead_code)] Option<std::fs::File>);

/// The SQLite file `cfg.url` names. An error for in-memory databases.
pub fn sqlite_file(cfg: &DatabaseConfig) -> Result<std::path::PathBuf, AppError> {
    let opts = SqliteConnectOptions::from_str(&cfg.url)?;
    let file = opts.get_filename();
    if file.as_os_str().is_empty() || file.to_string_lossy().contains(":memory:") {
        return Err(AppError::Config("database.url: an in-memory database has no file".into()));
    }
    Ok(file.to_path_buf())
}

/// Take the SQLite file's lock (`<file>.lock`), or say who has it. In-memory databases
/// have nothing to lock.
pub fn lock(cfg: &DatabaseConfig) -> Result<Lock, AppError> {
    // Postgres serves several clients by design; the lock is for SQLite's one file.
    if is_postgres(&cfg.url) {
        return Ok(Lock(None));
    }
    let opts = SqliteConnectOptions::from_str(&cfg.url)?;
    let file = opts.get_filename();
    if file.as_os_str().is_empty() || file.to_string_lossy().contains(":memory:") {
        return Ok(Lock(None));
    }
    let path = std::path::PathBuf::from(format!("{}.lock", file.display()));
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| AppError::Config(format!("database.url: {}: {e}", dir.display())))?;
    }
    let handle = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| AppError::Config(format!("database.url: {}: {e}", path.display())))?;
    match handle.try_lock() {
        Ok(()) => Ok(Lock(Some(handle))),
        Err(std::fs::TryLockError::WouldBlock) => Err(AppError::Config(format!(
            "another intf is already serving {} (it holds {}). SQLite allows one panel per database: \
             stop the other one first, or use Postgres to run more.",
            file.display(),
            path.display()
        ))),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(AppError::Config(format!("database.url: locking {}: {e}", path.display())))
        }
    }
}

/// Migrations, embedded at build time: one folder per database, the same versions in each.
static SQLITE: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");
static POSTGRES: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations-pg");

/// Run pending migrations.
pub async fn migrate(pool: &Pool) -> Result<(), AppError> {
    match pool {
        Pool::Sqlite(p) => SQLITE.run(p).await?,
        Pool::Postgres(p) => POSTGRES.run(p).await?,
    }
    Ok(())
}

/// How many embedded migrations the database hasn't applied yet.
pub async fn pending(pool: &Pool) -> Result<usize, AppError> {
    let (migrator, exists) = match pool {
        Pool::Sqlite(_) => {
            (&SQLITE, "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')")
        }
        Pool::Postgres(_) => {
            (&POSTGRES, "SELECT EXISTS (SELECT 1 FROM pg_tables WHERE tablename = '_sqlx_migrations')")
        }
    };
    let has_table: bool = store::run!(pool, |p| sqlx::query_scalar(exists).fetch_one(p).await)?;
    let applied: Vec<i64> = if has_table {
        store::run!(pool, |p| sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(p)
            .await)?
    } else {
        Vec::new()
    };
    Ok(migrator.iter().filter(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version)).count())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn file_database_gets_wal_foreign_keys_and_busy_timeout() {
        let dir = std::env::temp_dir().join(format!("intf-db-test-{}", std::process::id()));
        let cfg = DatabaseConfig {
            url: format!("sqlite://{}/nested/test.db", dir.display()),
            busy_timeout: Duration::from_millis(1234),
            pool: db::PoolConfig::default(),
        };
        let db = connect(&cfg).await.expect("connect");
        let Pool::Sqlite(sqlite) = &db else { panic!("a sqlite:// url opens SQLite") };

        // `pragma_<name>` table-valued functions; busy_timeout's column is `timeout`.
        let row: (String, i64, i64) = sqlx::query_as(
            "SELECT (SELECT journal_mode FROM pragma_journal_mode), \
                    (SELECT foreign_keys FROM pragma_foreign_keys), \
                    (SELECT timeout FROM pragma_busy_timeout)",
        )
        .fetch_one(sqlite)
        .await
        .expect("pragmas");
        assert_eq!(row, ("wal".to_owned(), 1, 1234));

        assert!(pending(&db).await.expect("pending") > 0, "a new database has every migration to run");
        migrate(&db).await.expect("migrate");
        assert_eq!(pending(&db).await.expect("pending"), 0);

        // One panel per file: a second lock is refused, and freed when the first goes.
        let first = lock(&cfg).expect("first");
        let err = lock(&cfg).err().expect("second refused").to_string();
        assert!(err.contains("another intf is already serving"), "{err}");
        drop(first);
        lock(&cfg).expect("free again");

        sqlite.close().await;
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
