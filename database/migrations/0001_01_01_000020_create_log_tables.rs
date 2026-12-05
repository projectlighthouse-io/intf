use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("log_sources", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table.enumeration("kind", ["journald_unit", "file"]);
            table.string("target");
            table.boolean("enabled").default(true);
            table.big_integer("dropped_lines").default(0);
            table.text("error").nullable();
            table.timestamp("created_at");

            table.unique(["machine_id", "kind", "target"]);
            table.check("log_sources_target_check", db::raw!("LENGTH(target) BETWEEN 1 AND 255"));
            table.check("log_sources_dropped_lines_check", col("dropped_lines").ge(0));
            if sqlite {
                table.check("log_sources_enabled_check", col("enabled").is_in([0, 1]));
            }
        })
        .await?;

    tx.schema()
        .create("log_lines", |table| {
            table.id();
            table.foreign_id("log_source_id").constrained().restrict_on_delete();
            table.big_integer("logged_at");
            table.enumeration("level", ["debug", "info", "notice", "warning", "error", "critical"]);
            table.text("message");

            table.index(["log_source_id", "logged_at"]);
        })
        .await?;

    // Full-text search on `message` (`store::logs`), which the schema builder can't set up: its
    // full-text index runs neither on SQLite nor on a stored `tsvector` column.
    if sqlite {
        // An FTS5 index over the table, kept by triggers (log lines are never updated).
        tx.query(
            "CREATE VIRTUAL TABLE log_lines_fts USING fts5 (message, content = 'log_lines', content_rowid = 'id')",
        )
        .statement()
        .await?;
        tx.query(
            "CREATE TRIGGER log_lines_fts_insert AFTER INSERT ON log_lines BEGIN \
             INSERT INTO log_lines_fts (rowid, message) VALUES (new.id, new.message); END",
        )
        .statement()
        .await?;
        tx.query(
            "CREATE TRIGGER log_lines_fts_delete AFTER DELETE ON log_lines BEGIN \
             INSERT INTO log_lines_fts (log_lines_fts, rowid, message) VALUES ('delete', old.id, old.message); END",
        )
        .statement()
        .await?;
    } else {
        // A generated `tsvector` column (the builder has no such type), and its GIN index.
        tx.query(
            "ALTER TABLE log_lines ADD COLUMN message_tsv TSVECTOR \
             GENERATED ALWAYS AS (TO_TSVECTOR('simple', message)) STORED",
        )
        .statement()
        .await?;
        tx.schema()
            .alter("log_lines", |table| {
                table.index("message_tsv").algorithm("gin");
            })
            .await?;
    }
    Ok(())
}
