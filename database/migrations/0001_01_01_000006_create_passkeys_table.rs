use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("passkeys", |table| {
            table.id();
            table.uuid("public_id").unique();
            table.foreign_id("user_id").index().constrained();
            table.string("name");
            table.binary("credential_id").unique();
            table.uuid("user_handle");
            table.jsonb("credential");
            table.big_integer("last_used_at").nullable();
            table.timestamp("created_at");
        })
        .await
}
