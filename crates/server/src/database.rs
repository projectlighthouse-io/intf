//! Opening the SQLite database with the settings every connection needs.

use std::str::FromStr;

use db::Db;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::{config::DatabaseConfig, error::AppError, state::Primary};

/// Open the pool. Every connection gets `foreign_keys = ON` (SQLite defaults to off),
/// WAL (readers don't block the writer) and a busy timeout (writers wait instead of
/// failing at once). Creates the database file and its directory if missing.
pub async fn connect(cfg: &DatabaseConfig) -> Result<Db<Primary>, AppError> {
    cfg.pool.check().map_err(|e| AppError::Config(e.to_string()))?;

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

    let pool = SqlitePoolOptions::new()
        .max_connections(cfg.pool.max_connections)
        .min_connections(cfg.pool.min_connections)
        .acquire_timeout(cfg.pool.acquire_timeout)
        .idle_timeout(cfg.pool.idle_timeout)
        .max_lifetime(cfg.pool.max_lifetime)
        .connect_with(opts)
        .await?;
    Ok(Db::from_pool(pool))
}

/// While alive, this process owns the SQLite file: SQLite allows one panel per database.
/// Released when dropped or when the process exits (the OS drops the lock).
pub struct Lock(#[allow(dead_code)] Option<std::fs::File>);

/// Take the SQLite file's lock (`<file>.lock`), or say who has it. In-memory databases
/// have nothing to lock.
pub fn lock(cfg: &DatabaseConfig) -> Result<Lock, AppError> {
    let opts = SqliteConnectOptions::from_str(&cfg.url)?;
    let file = opts.get_filename();
    if file.as_os_str().is_empty() || file.to_string_lossy().contains(":memory:") {
        return Ok(Lock(None));
    }
    let path = std::path::PathBuf::from(format!("{}.lock", file.display()));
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

/// Migrations from `migrations/`, embedded at build time.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Run pending migrations.
pub async fn migrate(db: &Db<Primary>) -> Result<(), AppError> {
    MIGRATOR.run(db.pool()).await?;
    Ok(())
}

/// How many embedded migrations the database hasn't applied yet.
pub async fn pending(db: &Db<Primary>) -> Result<usize, AppError> {
    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(db.pool())
    .await?;
    let applied: Vec<i64> = if has_table {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success").fetch_all(db.pool()).await?
    } else {
        Vec::new()
    };
    Ok(MIGRATOR.iter().filter(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version)).count())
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

        // `pragma_<name>` table-valued functions; busy_timeout's column is `timeout`.
        let row: (String, i64, i64) = sqlx::query_as(
            "SELECT (SELECT journal_mode FROM pragma_journal_mode), \
                    (SELECT foreign_keys FROM pragma_foreign_keys), \
                    (SELECT timeout FROM pragma_busy_timeout)",
        )
        .fetch_one(db.pool())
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

        db.pool().close().await;
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
