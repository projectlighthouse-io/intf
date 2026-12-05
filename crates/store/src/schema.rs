//! Running the schema's migrations: Laravel's (`database/migrations`, which the app compiles
//! with `laravel::db::migrations!`), recorded in Laravel's `migrations` table.
//!
//! Databases made before them (v0.2.0 and the builds after it) were migrated by sqlx and record
//! that in `_sqlx_migrations`. [`migrate`] first brings such a database up to the last legacy
//! migration ([`upgrade_legacy`], from the SQL kept in `database/legacy/`), then runs Laravel's:
//! the baseline sees `_sqlx_migrations` and only gets recorded. `_sqlx_migrations` stays, as the
//! record of that history and so the previous build can still start on the database.

use laravel::db::Migrations;
use laravel_database::db::migrations::Migrator;

use crate::Pool;

/// The legacy sqlx migrations on SQLite: only for upgrading old databases ([`upgrade_legacy`])
/// and for tests that build an old schema.
pub static LEGACY_SQLITE: sqlx::migrate::Migrator = sqlx::migrate!("../../database/legacy/sqlite");
/// The legacy sqlx migrations on Postgres, as [`LEGACY_SQLITE`].
pub static LEGACY_POSTGRES: sqlx::migrate::Migrator = sqlx::migrate!("../../database/legacy/postgres");

/// The table sqlx recorded its migrations in.
pub const LEGACY_TABLE: &str = "_sqlx_migrations";

/// The legacy migrations for `pool`'s database.
pub fn legacy(pool: &Pool) -> &'static sqlx::migrate::Migrator {
    match pool {
        Pool::Sqlite(_) => &LEGACY_SQLITE,
        Pool::Postgres(_) => &LEGACY_POSTGRES,
    }
}

/// Whether the default connection's database was made by the legacy migrations. Needs a Laravel
/// context.
pub async fn is_legacy() -> laravel::Result<bool> {
    laravel::db::default_connection()?.schema().has_table(LEGACY_TABLE).await
}

/// On a database the legacy migrations made, apply the ones it's missing. Returns whether it
/// was one. `pool` is the default connection's pool.
pub async fn upgrade_legacy(pool: &Pool) -> laravel::Result<bool> {
    if !is_legacy().await? {
        return Ok(false);
    }
    let applied = match pool {
        Pool::Sqlite(p) => LEGACY_SQLITE.run(p).await,
        Pool::Postgres(p) => LEGACY_POSTGRES.run(p).await,
    };
    applied.map_err(|e| laravel::Error::msg(format!("legacy migrations: {e}")))?;
    Ok(true)
}

/// Bring the default connection's database up to date: the legacy migrations it's missing, if
/// it's a legacy database, then the pending `migrations` in one new batch. `starting` gets each
/// one's name before it runs. Returns how many of `migrations` ran.
pub async fn migrate(pool: &Pool, migrations: &Migrations, starting: impl FnMut(&str)) -> laravel::Result<usize> {
    upgrade_legacy(pool).await?;
    migrator(migrations)?.migrate(starting).await
}

/// How many of `migrations` haven't run on the default connection's database.
pub async fn pending(migrations: &Migrations) -> laravel::Result<usize> {
    let ran = migrator(migrations)?.ran().await?;
    Ok(migrations.by_name().into_keys().filter(|name| !ran.iter().any(|r| r.name == *name)).count())
}

fn migrator(migrations: &Migrations) -> laravel::Result<Migrator<'_>> {
    Ok(Migrator { connection: laravel::db::default_connection()?, migrations })
}
