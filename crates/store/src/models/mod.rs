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
//! - Read-then-write work runs in `laravel::db::transaction`, starting with [`write_lock`];
//!   every query inside it, model or `db::table`, joins it. Raw `sqlx` queries don't: never
//!   mix the two in one transaction (on in-memory SQLite, with one connection, it hangs).
//! - Errors become store errors through [`db`].

mod access;
mod activity;
mod known_devices;
mod rollouts;

pub(crate) use access::{AccessRule, FirewallState};
pub(crate) use activity::{ActivityEvent, Notification};
pub(crate) use known_devices::KnownDevice;
pub(crate) use rollouts::AgentRollout;

use domain::{store::StoreError, time::Timestamp};
use laravel::{
    db,
    model::{Column, Model},
};

/// A model whose table soft-deletes rows by setting `deleted_at`.
#[expect(dead_code, reason = "first implemented by pools (wave 4) and alert_channels (wave 8)")]
pub(crate) trait SoftDeletes: Model {
    /// The `deleted_at` column.
    const DELETED_AT: Column<Self, Option<Timestamp>>;
}

/// Only rows that aren't soft-deleted: `Pool::query().scope(alive)`.
#[expect(dead_code, reason = "first used by pools (wave 4)")]
pub(crate) fn alive<M: SoftDeletes>(query: db::Builder<M>) -> db::Builder<M> {
    query.filter(M::DELETED_AT.is_null())
}

/// Take the write lock at the start of a transaction, as [`crate::BeginWrite`] does for raw
/// transactions: on Postgres a transaction-scoped advisory lock, one writer at a time. On
/// SQLite there's nothing to take (Laravel begins deferred transactions, not `IMMEDIATE`), so
/// a transaction there must write before it reads, or it can fail with `SQLITE_BUSY` when
/// another writer gets in between.
pub(crate) async fn write_lock(postgres: bool) -> laravel::Result<()> {
    if postgres {
        db::query!("SELECT PG_ADVISORY_XACT_LOCK(1)").select().await?;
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

/// A Laravel error as a `std::error::Error`, for [`StoreError::Db`].
#[derive(Debug)]
struct Laravel(laravel::Error);

impl std::fmt::Display for Laravel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for Laravel {}
