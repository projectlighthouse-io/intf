use laravel::db::{self, AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("api_tokens", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("user_id").constrained();
            table.string("name");
            table.string("token_hash").unique();
            table.big_integer("expires_at").nullable();
            table.timestamp("created_at").default(if sqlite {
                db::raw!("STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')")
            } else {
                db::raw!("NOW() AT TIME ZONE 'UTC'")
            });
            table.jsonb("scopes").default("[]");
            table.big_integer("last_used_at").nullable();
        })
        .await
}
