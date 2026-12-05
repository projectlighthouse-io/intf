use laravel::db::{self, AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("instance_settings", |table| {
            table.string("key").primary();
            table.jsonb("value");
            table.timestamp("updated_at");

            // Postgres's `jsonb` only holds JSON; SQLite's text needs the check.
            if sqlite {
                table.check("instance_settings_value_check", db::raw!("JSON_VALID(value)"));
            }
        })
        .await
}
