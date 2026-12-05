use laravel::db::{self, AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("social_accounts", |table| {
            table.id();
            table.foreign_id("user_id").index().constrained();
            table.string("provider");
            table.string("provider_id");
            table.timestamp("created_at").default(if sqlite {
                db::raw!("STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')")
            } else {
                db::raw!("NOW() AT TIME ZONE 'UTC'")
            });
            table.string("email").nullable();
            table.string("username").nullable();
            table.text("avatar_url").nullable();
            table.big_integer("last_used_at").nullable();

            table.unique(["provider", "provider_id"]);
        })
        .await
}
