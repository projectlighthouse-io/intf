use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("teams", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("organization_id").nullable().constrained();
            table.string("name");
            table.string("mesh_range").default("10.80.0.0/16");

            table.unique(["organization_id", "name"]);
        })
        .await?;

    tx.schema()
        .create("team_members", |table| {
            table.foreign_id("team_id").constrained();
            table.foreign_id("user_id").index();
            table.string("role");

            table.primary(["team_id", "user_id"]);
        })
        .await?;

    tx.schema()
        .create("team_invitations", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.string("scope");
            table.big_integer("scope_id");
            table.string("email");
            table.string("role");
            table.string("token_hash").unique();
            table.big_integer("invited_by");
            table.big_integer("expires_at");

            table.index(["scope", "scope_id"]);
        })
        .await
}
