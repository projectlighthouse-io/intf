//! Laravel models over our tables, private to the store: the store traits stay the contract,
//! and these are only how a method reads and writes its rows.
//!
//! The conventions every table follows (see docs/models-plan.md, Findings, for why):
//!
//! - One file per table group; models are `pub(crate)` and never leave the crate. A model is a
//!   row: the domain type comes from it with `From`/`TryFrom` in the same file.
//! - `#[model(table = "..")]` names the table; the struct is named after a row of it.
//! - Typed columns: the `domain::ids` integer ids and `Timestamp` are `laravel::Newtype`, the
//!   stored enums `laravel::Enum`, JSON columns `db::Json`. The integer ids aren't `Serialize`
//!   (by design), so their fields carry `#[serde(skip)]`, and a model's key stays a plain `i64`
//!   (`ModelKey` needs `Serialize` and `Display`); convert to the typed id in `From`.
//! - Public uuids are stored as Laravel stores them (text on SQLite, `UUID` on Postgres), so the
//!   `domain::ids` public ids (`PoolUuid`, ...) are `laravel::Newtype` columns too: filter and
//!   read them directly.
//! - `created_at` and `updated_at` are Laravel's: name the fields so and type them
//!   `laravel::time::Timestamp` (`Option<_>` if nullable), and `#[model]` stamps them on create
//!   and update (microseconds, UTC). The domain type gets `domain::time::Timestamp::from(..)`
//!   (whole seconds). Where a store method takes `now` for them, set them from it with
//!   `now.to_laravel()` (a create or update that sets a timestamp keeps it). Raw SQL reads and
//!   binds them as `domain::time::Stamp`. Every other time column stays unix seconds
//!   (`Timestamp`).
//! - Tables with `deleted_at` (`pools`, `alert_channels`) implement [`SoftDeletes`], and every
//!   query on them goes through [`alive`] unless it means to see deleted rows.
//! - A model's key is its table's whole primary key, so find, save, delete and update by key
//!   reach exactly one row: `id`, or `machine_id` on the one-row-per-machine tables. A
//!   composite natural key is a UNIQUE constraint beside a surrogate `id`; a pivot table
//!   (`alert_rule_channels`) has no key of its own and no model.
//! - Read-then-write work runs in `laravel::db::transaction`, starting with [`write_lock`];
//!   every query inside it, model or `db::table`, joins it. Raw `sqlx` queries don't: never
//!   mix the two in one transaction (on in-memory SQLite, with one connection, it hangs).
//! - Errors become store errors through [`db`].

mod access;
mod activity;
mod alerts;
mod join;
mod known_devices;
pub(crate) mod logs;
pub(crate) mod machines;
pub(crate) mod mesh;
pub(crate) mod metrics;
mod pools;
mod rollouts;
pub(crate) mod teams;

pub(crate) use access::{AccessRule, FirewallState};
pub(crate) use activity::{ActivityEvent, Notification};
pub(crate) use alerts::{ALERT_RULE_CHANNELS, AlertChannelRow, AlertDeliveryRow, AlertRuleRow, AlertStateRow};
pub(crate) use join::{JoinAttemptRow, JoinTokenRow};
pub(crate) use known_devices::KnownDevice;
pub(crate) use pools::PoolRow;
pub(crate) use rollouts::AgentRollout;

use domain::{store::StoreError, time::Timestamp};
use laravel::{
    db,
    model::{Column, Model},
};

/// A model whose table soft-deletes rows by setting `deleted_at`.
pub(crate) trait SoftDeletes: Model {
    /// The `deleted_at` column.
    const DELETED_AT: Column<Self, Option<Timestamp>>;
}

/// Only rows that aren't soft-deleted: `Pool::query().scope(alive)`.
pub(crate) fn alive<M: SoftDeletes>(query: db::Builder<M>) -> db::Builder<M> {
    query.filter(M::DELETED_AT.is_null())
}

/// Take the write lock as the first statement of a `laravel::db::transaction`, so the work
/// after it (read, decide, write) runs one writer at a time and reads what every earlier writer
/// committed. Held until the transaction commits or rolls back. The same lock on both drivers,
/// for everything that must not interleave:
///
/// - Postgres: `PG_ADVISORY_XACT_LOCK(1)`, a transaction-scoped advisory lock. Writers queue on
///   it; readers outside it aren't blocked.
/// - SQLite: the database's write lock, which is what `BEGIN IMMEDIATE` takes. Laravel 0.1.2
///   only begins deferred transactions (`BEGIN`; its transaction API takes no begin mode), and
///   a deferred transaction that reads first works on a snapshot: its first write then fails
///   with `SQLITE_BUSY_SNAPSHOT` if another writer committed in between, and two read-then-write
///   transactions can both decide on the same stale read. So the lock is a write that changes
///   nothing: an `UPDATE` matching no row still upgrades the transaction to a writer (SQLite
///   takes the lock when the statement starts, not per row), waiting its turn under the
///   connection's busy timeout as `BEGIN IMMEDIATE` would. It touches `instance_settings`, a
///   table every install has; SQLite's lock is on the whole database, so the table doesn't
///   matter.
///
/// It must be the transaction's first statement: on SQLite a read before it would already
/// have fixed the snapshot. Public (as `store::write_lock`) for the app's (`intf`) own models, which
/// share the lock.
///
/// # Errors
/// The database.
pub async fn write_lock(postgres: bool) -> laravel::Result<()> {
    if postgres {
        db::query!("SELECT PG_ADVISORY_XACT_LOCK(1)").select().await?;
    } else {
        db::query!("UPDATE instance_settings SET key = key WHERE key = ''").update().await?;
    }
    Ok(())
}

/// Any Laravel database error as a store error.
pub(crate) fn db(e: laravel::Error) -> StoreError {
    match e.downcast_ref::<sqlx::Error>() {
        Some(sqlx::Error::RowNotFound) => StoreError::NotFound,
        Some(sqlx::Error::ColumnDecode { .. } | sqlx::Error::Decode(_)) => StoreError::Corrupt(format!("{e:#}")),
        _ if e.is::<laravel::model::ModelNotFound>() => StoreError::NotFound,
        _ => StoreError::Db(Box::new(Laravel(e))),
    }
}

/// A Laravel database error as a store error, with a unique-constraint failure as
/// [`StoreError::Taken`]: `fields` pairs a column (SQLite's message) or constraint name
/// (Postgres's) with the field reported, as [`crate::unique`] does for raw SQL.
pub(crate) fn unique(e: laravel::Error, fields: &[(&str, &'static str)]) -> StoreError {
    if let Some(d) =
        e.downcast_ref::<sqlx::Error>().and_then(sqlx::Error::as_database_error).filter(|d| d.is_unique_violation())
    {
        let msg = format!("{} {}", d.message(), d.constraint().unwrap_or_default());
        if let Some((_, field)) = fields.iter().find(|(column, _)| msg.contains(column)) {
            return StoreError::Taken(field);
        }
    }
    db(e)
}

/// A column value that failed its domain check on the way out of a row.
pub(crate) fn corrupt<E: std::fmt::Display>(column: &'static str) -> impl FnOnce(E) -> StoreError {
    move |e| StoreError::Corrupt(format!("{column}: {e}"))
}

/// A Laravel error as a `std::error::Error`, for [`StoreError::Db`].
#[derive(Debug)]
struct Laravel(laravel::Error);

impl std::fmt::Display for Laravel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for Laravel {}
