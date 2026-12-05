//! The baseline: every table, index and constraint the 33 legacy sqlx migrations built, squashed
//! into one migration (docs/models-plan.md, "Laravel project layout").
//!
//! The schema is driver-specific through and through (SQLite `STRICT` tables with column checks,
//! FTS5 and its triggers, `COLLATE NOCASE`; Postgres `citext`, a generated `tsvector` column with
//! its GIN index, partial unique indexes), which Laravel's schema builder can't write. So each
//! driver runs its schema as the legacy migrations left it, from `database/schema/`. Migrations
//! after this one use the schema builder.
//!
//! A database the legacy migrations made already has this schema: `intf migrate` first brings it
//! up to their last one (`store::schema::upgrade_legacy`), and this migration only records it.

use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("_sqlx_migrations").await? {
        return Ok(());
    }
    let schema = match tx.driver() {
        Driver::Sqlite => include_str!("../schema/baseline-sqlite.sql"),
        Driver::Postgres => include_str!("../schema/baseline-postgres.sql"),
        other => return Err(laravel::Error::msg(format!("intf runs on SQLite or Postgres, not {other}"))),
    };
    tx.query(schema).unprepared().await?;
    Ok(())
}
