//! The migrations (`database/migrations`, tables written with the schema builder) give a
//! database the legacy sqlx migrations made the schema a new one gets: one database migrated
//! fresh, one built by the legacy migrations up to v0.2.0 and then upgraded the way `intf
//! migrate` does it (the legacy migrations it's missing, then Laravel's, which set its tables
//! aside, create them anew and copy the rows back), and the two have the same tables, columns,
//! defaults, checks, keys, indexes and triggers. Postgres with `TEST_DATABASE_URL=postgres://…`.

mod common;

use store::{Pool, run};

/// The last legacy migration v0.2.0 shipped.
const V0_2_0: i64 = 20_261_130_000_030;

#[tokio::test]
async fn an_upgraded_database_gets_the_schema_a_new_one_gets() {
    let fresh = common::memory_app()
        .scope(async || {
            let db = common::memory().await;
            assert!(!store::schema::is_legacy().await.expect("legacy?"), "a new database never sees sqlx");
            assert_eq!(store::schema::pending(&common::migrations()).await.expect("pending"), 0);
            shape(&db.pool).await
        })
        .await;
    let upgraded = common::memory_app()
        .scope(async || {
            let pool = common::memory_at(V0_2_0).await;
            let versions: i64 =
                run!(&pool, |p| sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations").fetch_one(p).await)
                    .expect("legacy versions");
            assert_eq!(versions, 30, "v0.2.0's migrations");
            let all = common::migrations().by_name().len();
            assert_eq!(store::schema::pending(&common::migrations()).await.expect("pending"), all);
            common::migrate(&pool).await;
            assert!(!store::schema::is_legacy().await.expect("legacy?"), "`_sqlx_migrations` is dropped");
            assert_eq!(store::schema::pending(&common::migrations()).await.expect("pending"), 0);
            shape(&pool).await
        })
        .await;
    assert!(!fresh.is_empty());
    assert!(
        !upgraded.iter().any(|row| row.contains("_legacy_") || row.contains("intf_legacy")),
        "nothing set aside is left"
    );
    let (only_fresh, only_upgraded) = (diff(&fresh, &upgraded), diff(&upgraded, &fresh));
    assert!(
        only_fresh.is_empty() && only_upgraded.is_empty(),
        "only new:\n{}\n\nonly upgraded:\n{}",
        only_fresh.join("\n"),
        only_upgraded.join("\n")
    );
}

/// A row of `pragma_table_xinfo`: cid, name, type, notnull, default, pk, hidden.
type Column = (i64, String, String, i64, Option<String>, i64, i64);

fn diff(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().filter(|x| !b.contains(x)).cloned().collect()
}

/// The schema as rows of text, sorted, without the two migration tables.
async fn shape(pool: &Pool) -> Vec<String> {
    let mut rows = match pool {
        Pool::Sqlite(p) => {
            // The statements as SQLite keeps them (so checks, collations, FTS5 and
            // triggers compare too), then what the pragmas read from them.
            let mut rows: Vec<String> = sqlx::query_as::<_, (String, String, String, Option<String>)>(
                "SELECT type, name, tbl_name, sql FROM sqlite_master \
                 WHERE tbl_name NOT IN ('migrations', '_sqlx_migrations', 'sqlite_sequence')",
            )
            .fetch_all(p)
            .await
            .expect("sqlite_master")
            .into_iter()
            .map(|(kind, name, table, sql)| format!("{kind} {name} on {table}: {}", sql.unwrap_or_default()))
            .collect();
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT name FROM sqlite_master WHERE type = 'table' \
                 AND name NOT IN ('migrations', '_sqlx_migrations', 'sqlite_sequence')",
            )
            .fetch_all(p)
            .await
            .expect("tables");
            for table in tables {
                let columns: Vec<Column> = sqlx::query_as(
                    "SELECT cid, name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo($1)",
                )
                .bind(&table)
                .fetch_all(p)
                .await
                .expect("columns");
                rows.extend(columns.into_iter().map(|c| format!("column {table}: {c:?}")));
                let keys: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT \"table\", \"from\", COALESCE(\"to\", ''), on_update, on_delete \
                     FROM pragma_foreign_key_list($1)",
                )
                .bind(&table)
                .fetch_all(p)
                .await
                .expect("foreign keys");
                rows.extend(keys.into_iter().map(|k| format!("foreign key {table}: {k:?}")));
                let indexes: Vec<(String, i64, String, i64)> =
                    sqlx::query_as("SELECT name, \"unique\", origin, partial FROM pragma_index_list($1)")
                        .bind(&table)
                        .fetch_all(p)
                        .await
                        .expect("indexes");
                rows.extend(indexes.into_iter().map(|i| format!("index {table}: {i:?}")));
            }
            rows
        }
        Pool::Postgres(p) => {
            let rows: Vec<(String, String, String, String, String)> =
                sqlx::query_as(POSTGRES_SHAPE).fetch_all(p).await.expect("catalog");
            rows.into_iter().map(|r| format!("{r:?}")).collect()
        }
    };
    rows.sort();
    rows
}

/// Columns in order (types, nullability, defaults, generated expressions), constraints (checks,
/// keys, foreign keys) by name and definition, indexes by definition, sequences, triggers and
/// extensions, in the schema the connection uses.
const POSTGRES_SHAPE: &str = "
SELECT 'column', c.relname, a.attname,
       FORMAT_TYPE(a.atttypid, a.atttypmod) || ' notnull=' || a.attnotnull::TEXT || ' generated=' || a.attgenerated::TEXT,
       COALESCE(PG_GET_EXPR(d.adbin, d.adrelid), '') || ' #' || ROW_NUMBER() OVER (PARTITION BY c.relname ORDER BY a.attnum)::TEXT
FROM pg_attribute a
JOIN pg_class c ON c.oid = a.attrelid
LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
WHERE c.relnamespace = CURRENT_SCHEMA()::REGNAMESPACE AND c.relkind = 'r' AND a.attnum > 0 AND NOT a.attisdropped
  AND c.relname NOT IN ('migrations', '_sqlx_migrations')
UNION ALL
SELECT 'constraint', c.relname, k.conname, k.contype::TEXT, PG_GET_CONSTRAINTDEF(k.oid)
FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid
WHERE c.relnamespace = CURRENT_SCHEMA()::REGNAMESPACE AND c.relname NOT IN ('migrations', '_sqlx_migrations')
UNION ALL
SELECT 'index', tablename, indexname, indexdef, ''
FROM pg_indexes WHERE schemaname = CURRENT_SCHEMA() AND tablename NOT IN ('migrations', '_sqlx_migrations')
UNION ALL
SELECT 'sequence', sequencename, data_type::TEXT, increment_by::TEXT, ''
FROM pg_sequences WHERE schemaname = CURRENT_SCHEMA() AND sequencename NOT IN ('migrations_id_seq')
UNION ALL
SELECT 'trigger', c.relname, t.tgname, PG_GET_TRIGGERDEF(t.oid), ''
FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
WHERE NOT t.tgisinternal AND c.relnamespace = CURRENT_SCHEMA()::REGNAMESPACE
UNION ALL
SELECT 'extension', extname, '', '', '' FROM pg_extension";
