use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("organizations", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.string("name");
        })
        .await?;

    tx.schema()
        .create("organization_members", |table| {
            table.foreign_id("organization_id").constrained();
            table.foreign_id("user_id").index();
            table.string("role");

            table.primary(["organization_id", "user_id"]);
        })
        .await
}
