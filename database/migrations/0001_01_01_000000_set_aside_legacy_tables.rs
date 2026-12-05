//! Upgrading a database made before these migrations (v0.2.0's sqlx migrations, or the squashed
//! baseline that replaced them for a while): move its tables aside so the migrations after this
//! one create every table the way they do on a new database. The last migration,
//! `copy_legacy_tables`, copies the rows back in and drops what this one set aside. On a new
//! database it does nothing. See `store::schema::set_aside_legacy_tables`.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    store::schema::set_aside_legacy_tables(tx).await
}
