//! SQLite implementations of the store traits in `domain::store`.
//!
//! Queries name their columns (never `select *`) and are checked by the tests in
//! `tests/`, which run them against the real migrations on an in-memory database.

mod activity;
mod connections;
mod join;
mod machines;
mod mesh;
mod pools;
mod teams;

use domain::store::StoreError;
use sqlx::SqlitePool;

/// All stores, on one SQLite pool. Cheap to clone.
#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// Use an open pool. Its connections must have `foreign_keys = ON`.
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// A write transaction that takes the write lock up front. SQLite's default (deferred)
    /// transaction reads first and fails with `SQLITE_BUSY` if another writer got in
    /// between; IMMEDIATE makes concurrent writers wait their turn instead. Used where we
    /// read then write based on what we read (allocating a network or an address).
    async fn write_tx(&self) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, StoreError> {
        self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(db)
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

/// Map a unique-constraint failure to [`StoreError::Taken`]. `fields` pairs a column
/// named in SQLite's message (`UNIQUE constraint failed: machines.pool_id, machines.name`)
/// with the field reported to the caller. Anything else goes through [`db`].
fn unique(e: sqlx::Error, fields: &[(&str, &'static str)]) -> StoreError {
    if let Some(d) = e.as_database_error().filter(|d| d.is_unique_violation()) {
        let msg = d.message();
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
