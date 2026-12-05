use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("totp_secrets", |table| {
            table.foreign_id("user_id").primary().constrained();
            table.binary("secret_encrypted");
            table.big_integer("confirmed_at").nullable();
            table.big_integer("last_used_step").nullable();
            table.timestamp("created_at");
        })
        .await?;

    tx.schema()
        .create("backup_codes", |table| {
            table.id();
            table.foreign_id("user_id").index().constrained();
            // SHA-256 of the code; the codes themselves are shown once.
            table.binary("code_hash");
            table.big_integer("used_at").nullable();
        })
        .await?;

    tx.schema()
        .create("trusted_devices", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("user_id").index().constrained();
            table.binary("token_hash").unique();
            table.text("user_agent").nullable();
            table.string("ip").nullable();
            table.big_integer("expires_at");
            table.big_integer("last_used_at").nullable();
            table.timestamp("created_at");
        })
        .await
}
