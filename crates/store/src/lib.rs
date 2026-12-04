//! The store traits in `domain::store`, on SQLite or Postgres.
//!
//! Each query is written once and runs on either database: placeholders are `$N` (SQLite
//! binds those by number too), and `run!` expands a method body once per backend. Where
//! the dialects differ, the body matches on [`Pool`] itself. Queries name their columns
//! (never `SELECT *`) and are checked by the tests in `tests/` against the real migrations.

// `run!` must be defined before the modules that use it.
/// Run `$body` with `$p` bound to the concrete pool: the same code, compiled once for
/// each database.
#[macro_export]
macro_rules! run {
    ($pool:expr, |$p:ident| $body:expr) => {
        match $pool {
            $crate::Pool::Sqlite($p) => $body,
            $crate::Pool::Postgres($p) => $body,
        }
    };
}

mod access;
mod activity;
mod alerts;
mod connections;
mod join;
mod logs;
mod machines;
mod mesh;
mod models;
mod notifications;
mod pools;
mod rollouts;
mod teams;

use std::future::Future;

use domain::store::StoreError;
use sqlx::{PgPool, SqlitePool, Transaction};

/// The database the stores use.
#[derive(Debug, Clone)]
pub enum Pool {
    /// One file, one instance.
    Sqlite(SqlitePool),
    /// A server; what App Platform and multi-instance setups use.
    Postgres(PgPool),
}

impl Pool {
    /// Which database, for logs and the few places where SQL differs.
    pub fn is_postgres(&self) -> bool {
        matches!(self, Self::Postgres(_))
    }

    /// Close every connection, e.g. before replacing a SQLite file.
    pub async fn close(&self) {
        run!(self, |p| p.close().await);
    }
}

/// All stores, on one pool. Cheap to clone.
#[derive(Debug, Clone)]
pub struct SqlStore {
    pool: Pool,
    /// The application the store was made in, for model queries called from outside one.
    app: Option<laravel::context::Context>,
}

/// The old name, from when the store was SQLite only.
pub type SqliteStore = SqlStore;

impl SqlStore {
    /// Use an open pool. SQLite connections must have `foreign_keys = ON`.
    /// Made inside a Laravel application (as the server and the store tests do), model queries
    /// called from outside one (a test calling the store directly) run in that application.
    pub fn new(pool: impl Into<Pool>) -> Self {
        Self { pool: pool.into(), app: laravel::context::Context::current() }
    }

    /// Run `work` (model queries) in a Laravel application: the caller's, or else the one the
    /// store was made in. Laravel's database calls panic outside one.
    async fn in_app<T>(&self, work: impl Future<Output = T>) -> T {
        // Boxed: model futures are large, and a debug build's test thread stack is small.
        let work = Box::pin(work);
        match (laravel::context::Context::current(), &self.app) {
            (None, Some(app)) => app.clone().scope(work).await,
            _ => work.await,
        }
    }

    /// The database pool, for callers that need the backend (migrations, backups).
    pub fn db_pool(&self) -> &Pool {
        &self.pool
    }
}

impl From<SqlitePool> for Pool {
    fn from(p: SqlitePool) -> Self {
        Self::Sqlite(p)
    }
}

impl From<PgPool> for Pool {
    fn from(p: PgPool) -> Self {
        Self::Postgres(p)
    }
}

/// A write transaction for read-then-write work (allocating a network or an address,
/// spending a token use): concurrent writers wait their turn instead of failing.
trait BeginWrite {
    type Db: sqlx::Database;
    fn begin_write(&self) -> impl Future<Output = Result<Transaction<'static, Self::Db>, StoreError>> + Send;
}

impl BeginWrite for SqlitePool {
    type Db = sqlx::Sqlite;

    /// SQLite's default (deferred) transaction reads first and fails with `SQLITE_BUSY` if
    /// another writer got in between; IMMEDIATE takes the write lock up front.
    async fn begin_write(&self) -> Result<Transaction<'static, sqlx::Sqlite>, StoreError> {
        self.begin_with("BEGIN IMMEDIATE").await.map_err(db)
    }
}

impl BeginWrite for PgPool {
    type Db = sqlx::Postgres;

    /// The same guarantee as SQLite's: one writer at a time, through a transaction-scoped
    /// advisory lock released at commit or rollback.
    // ponytail: one global write lock, like SQLite's; per-pool locks if writes ever contend.
    async fn begin_write(&self) -> Result<Transaction<'static, sqlx::Postgres>, StoreError> {
        let mut tx = self.begin().await.map_err(db)?;
        sqlx::query("SELECT PG_ADVISORY_XACT_LOCK(1)").execute(&mut *tx).await.map_err(db)?;
        Ok(tx)
    }
}

/// Any sqlx error as a store error.
fn db(e: sqlx::Error) -> StoreError {
    match e {
        sqlx::Error::RowNotFound => StoreError::NotFound,
        sqlx::Error::ColumnDecode { index, source } => StoreError::Corrupt(format!("{index}: {source}")),
        sqlx::Error::Decode(source) => StoreError::Corrupt(source.to_string()),
        other => StoreError::Db(Box::new(other)),
    }
}

/// Map a unique-constraint failure to [`StoreError::Taken`]. `fields` pairs a name with
/// the field reported to the caller: a column as SQLite's message writes it
/// (`UNIQUE constraint failed: machines.pool_id, machines.name`) or a constraint or index
/// name as Postgres reports it (`machines_pool_name`, `machines_wg_public_key_key`).
/// Anything else goes through [`db`].
fn unique(e: sqlx::Error, fields: &[(&str, &'static str)]) -> StoreError {
    if let Some(d) = e.as_database_error().filter(|d| d.is_unique_violation()) {
        let msg = format!("{} {}", d.message(), d.constraint().unwrap_or_default());
        if let Some((_, field)) = fields.iter().find(|(column, _)| msg.contains(column)) {
            return StoreError::Taken(field);
        }
    }
    db(e)
}

/// `NotFound` when an update or delete matched no row.
fn one_row(rows_affected: u64) -> Result<(), StoreError> {
    if rows_affected == 0 { Err(StoreError::NotFound) } else { Ok(()) }
}
