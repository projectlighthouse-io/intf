//! Running the schema's migrations: Laravel's (`database/migrations`, which the app compiles
//! with `laravel::db::migrations!`), recorded in Laravel's `migrations` table.
//!
//! Databases made before them (v0.2.0 and the builds after it) were migrated by sqlx and record
//! that in `_sqlx_migrations`. [`migrate`] first brings such a database up to the last legacy
//! migration ([`upgrade_legacy`], from the SQL kept in `database/legacy/`), then runs Laravel's,
//! which convert it: the first one sets the legacy tables aside ([`set_aside_legacy_tables`]),
//! the per-table migrations create the tables as they do on a new database, and the last one
//! copies the rows over and drops what was set aside, `_sqlx_migrations` included
//! ([`copy_legacy_tables`]). So an upgraded database ends on exactly the schema a new one gets.

use laravel::db::{AnyTransaction, Driver, Migrations};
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

/// The tables the legacy migrations made, parents before the tables that reference them (rows
/// copy in this order: Postgres checks foreign keys per statement). The one cycle,
/// `pools.hub_machine_id` → `machines`, is filled in after `machines`.
pub const LEGACY_TABLES: [&str; 42] = [
    "users",
    "password_resets",
    "sessions",
    "api_tokens",
    "email_verifications",
    "totp_secrets",
    "backup_codes",
    "trusted_devices",
    "passkeys",
    "social_accounts",
    "known_devices",
    "organizations",
    "organization_members",
    "teams",
    "team_members",
    "team_invitations",
    "instance_settings",
    "pools",
    "machines",
    "machine_facts",
    "machine_presence",
    "machine_labels",
    "agent_connections",
    "join_tokens",
    "join_attempts",
    "mesh_links",
    "ping_runs",
    "terminal_sessions",
    "activity_events",
    "notifications",
    "access_rules",
    "firewall_states",
    "alert_channels",
    "alert_rules",
    "alert_rule_channels",
    "alert_states",
    "alert_deliveries",
    "machine_metrics",
    "metric_rollups",
    "log_sources",
    "log_lines",
    "agent_rollouts",
];

/// Where Postgres keeps the legacy tables between [`set_aside_legacy_tables`] and
/// [`copy_legacy_tables`].
const LEGACY_SCHEMA: &str = "intf_legacy";
/// The prefix SQLite renames the legacy tables with in between.
const LEGACY_PREFIX: &str = "_legacy_";

/// The migration that ran the squashed legacy schema before the schema builder replaced it. A
/// database from those builds records it; nothing runs it any more.
const BASELINE: &str = "0001_01_01_000000_create_intf_schema";

/// On a database the legacy migrations (or the baseline that squashed them) made, move its
/// tables out of the way so the per-table migrations can create theirs: on Postgres into the
/// `intf_legacy` schema (indexes, constraints and owned sequences move with them), on SQLite
/// renamed to `_legacy_<name>` after dropping their indexes (SQLite index names are per
/// database) and the log search index (`log_lines_fts` and its triggers; the new `log_lines`
/// triggers fill the new one as rows copy). Does nothing on a new database. The first migration.
pub async fn set_aside_legacy_tables(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("users").await? {
        return Ok(());
    }
    match tx.driver() {
        Driver::Postgres => {
            statement(tx, format!("CREATE SCHEMA {LEGACY_SCHEMA}")).await?;
            for table in LEGACY_TABLES {
                statement(tx, format!("ALTER TABLE {table} SET SCHEMA {LEGACY_SCHEMA}")).await?;
            }
        }
        Driver::Sqlite => {
            for trigger in ["log_lines_fts_insert", "log_lines_fts_delete"] {
                statement(tx, format!("DROP TRIGGER IF EXISTS {trigger}")).await?;
            }
            statement(tx, "DROP TABLE IF EXISTS log_lines_fts".to_owned()).await?;
            let indexes = tx
                .query("SELECT name, tbl_name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL")
                .select()
                .await?;
            for row in indexes {
                let name: String = row.try_get("name")?;
                let table: String = row.try_get("tbl_name")?;
                if LEGACY_TABLES.contains(&table.as_str()) {
                    statement(tx, format!("DROP INDEX \"{name}\"")).await?;
                }
            }
            for table in LEGACY_TABLES {
                statement(tx, format!("ALTER TABLE {table} RENAME TO {LEGACY_PREFIX}{table}")).await?;
            }
        }
        other => return Err(laravel::Error::msg(format!("intf runs on SQLite or Postgres, not {other}"))),
    }
    Ok(())
}

/// After the per-table migrations created the tables, copy every row from the tables
/// [`set_aside_legacy_tables`] moved, keep each table's id counter where it was (deleted ids
/// aren't reused), then drop the legacy tables, `_sqlx_migrations` and the baseline's row in
/// `migrations`. Does nothing unless tables were set aside. The last migration.
pub async fn copy_legacy_tables(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let driver = tx.driver();
    let set_aside = match driver {
        Driver::Postgres => {
            let n: Option<i64> =
                tx.query("SELECT COUNT(*) FROM pg_namespace WHERE nspname = 'intf_legacy'").scalar().await?;
            n.unwrap_or(0) > 0
        }
        _ => tx.schema().has_table(format!("{LEGACY_PREFIX}users")).await?,
    };
    if !set_aside {
        return Ok(());
    }
    let legacy = |table: &str| match driver {
        Driver::Postgres => format!("{LEGACY_SCHEMA}.{table}"),
        _ => format!("{LEGACY_PREFIX}{table}"),
    };

    for table in LEGACY_TABLES {
        // The generated search column (Postgres `log_lines.message_tsv`) fills itself.
        let all = tx.schema().columns(table).await?;
        let counted = all.iter().any(|c| c.name == "id" && c.auto_increment);
        let columns: Vec<String> = all.into_iter().map(|c| c.name).filter(|c| c != "message_tsv").collect();
        let names = columns.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
        // `machines` isn't filled yet, so the pools' hubs follow it.
        let values = columns
            .iter()
            .map(|c| if table == "pools" && c == "hub_machine_id" { "NULL".to_owned() } else { format!("\"{c}\"") })
            .collect::<Vec<_>>()
            .join(", ");
        statement(tx, format!("INSERT INTO {table} ({names}) SELECT {values} FROM {}", legacy(table))).await?;
        if table == "machines" {
            let pools = legacy("pools");
            statement(
                tx,
                format!(
                    "UPDATE pools SET hub_machine_id = (SELECT l.hub_machine_id FROM {pools} l WHERE l.id = pools.id) \
                     WHERE EXISTS (SELECT 1 FROM {pools} l WHERE l.id = pools.id AND l.hub_machine_id IS NOT NULL)"
                ),
            )
            .await?;
        }
        if counted {
            keep_counter(tx, table, &legacy(table)).await?;
        }
    }

    match driver {
        Driver::Postgres => statement(tx, format!("DROP SCHEMA {LEGACY_SCHEMA} CASCADE")).await?,
        _ => {
            for table in LEGACY_TABLES.iter().rev() {
                statement(tx, format!("DROP TABLE {LEGACY_PREFIX}{table}")).await?;
            }
        }
    }
    statement(tx, format!("DROP TABLE IF EXISTS {LEGACY_TABLE}")).await?;
    if tx.schema().has_table("migrations").await? {
        statement(tx, format!("DELETE FROM migrations WHERE migration = '{BASELINE}'")).await?;
    }
    Ok(())
}

/// Carry `legacy`'s id counter over to `table`'s, which otherwise counts on from the copied ids.
async fn keep_counter(tx: &mut AnyTransaction<'_>, table: &str, legacy: &str) -> laravel::Result<()> {
    match tx.driver() {
        Driver::Postgres => {
            let old: Option<String> = tx
                .query(sqlx::AssertSqlSafe(format!("SELECT PG_GET_SERIAL_SEQUENCE('{legacy}', 'id')")))
                .scalar::<Option<String>>()
                .await?
                .flatten();
            let sql = match old {
                Some(old) => {
                    format!("SELECT SETVAL(PG_GET_SERIAL_SEQUENCE('{table}', 'id'), last_value, is_called) FROM {old}")
                }
                None => format!(
                    "SELECT SETVAL(PG_GET_SERIAL_SEQUENCE('{table}', 'id'), MAX(id)) FROM {table} HAVING MAX(id) IS NOT NULL"
                ),
            };
            statement(tx, sql).await
        }
        _ => {
            // Copying explicit ids moved the counter to the highest one; a legacy `AUTOINCREMENT`
            // counter may be higher still (rows deleted since).
            statement(
                tx,
                format!(
                    "INSERT INTO sqlite_sequence (name, seq) SELECT '{table}', seq FROM sqlite_sequence \
                     WHERE name = '{legacy}' AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = '{table}')"
                ),
            )
            .await?;
            statement(
                tx,
                format!(
                    "UPDATE sqlite_sequence SET seq = MAX(seq, (SELECT seq FROM sqlite_sequence WHERE name = '{legacy}')) \
                     WHERE name = '{table}' AND EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = '{legacy}')"
                ),
            )
            .await
        }
    }
}

async fn statement(tx: &mut AnyTransaction<'_>, sql: String) -> laravel::Result<()> {
    tx.query(sqlx::AssertSqlSafe(sql)).statement().await?;
    Ok(())
}
