//! Upgrading a database made before these migrations: copy the rows of the tables
//! `set_aside_legacy_tables` moved into the tables the migrations before this one created, keep
//! the id counters, then drop the legacy tables and `_sqlx_migrations`. One transaction: if a
//! row doesn't fit, nothing changes and `intf migrate` stops with the error. On a new database
//! it does nothing. See `store::schema::copy_legacy_tables`.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    store::schema::copy_legacy_tables(tx).await
}
