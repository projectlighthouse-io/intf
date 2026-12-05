use laravel::db::{self, AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("users", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.string("name").nullable();
            // Compared without case: `nocase` on SQLite, `citext` on Postgres (below).
            let email = table.string("email").unique();
            if sqlite {
                email.collation("nocase");
            }
            table.string("password_hash").nullable();
            table.remember_token();
            // Raw SQL inserts (and the tests' seeds) leave it to the default, written in
            // Laravel's own format, so it sorts with the times Laravel writes.
            table.timestamp("created_at").default(if sqlite {
                db::raw!("STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')")
            } else {
                db::raw!("NOW() AT TIME ZONE 'UTC'")
            });
            table.big_integer("email_verified_at").nullable();
            table.big_integer("current_team_id").nullable();
            table.big_integer("password_changed_at").nullable();
        })
        .await?;

    tx.schema()
        .create("password_resets", |table| {
            table.foreign_id("user_id").primary().constrained();
            table.string("token_hash");
            table.timestamp("created_at");
        })
        .await?;

    // The schema builder has no case-insensitive text type on Postgres.
    if !sqlite {
        tx.query("CREATE EXTENSION IF NOT EXISTS CITEXT").statement().await?;
        tx.query("ALTER TABLE users ALTER COLUMN email TYPE CITEXT").statement().await?;
    }
    Ok(())
}
