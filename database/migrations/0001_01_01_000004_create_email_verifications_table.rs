use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("email_verifications", |table| {
            table.id();
            table.foreign_id("user_id").index().constrained();
            let email = table.string("email");
            if sqlite {
                email.collation("nocase");
            }
            table.binary("token_hash").unique();
            table.big_integer("expires_at");
            table.big_integer("verified_at").nullable();
            table.timestamp("created_at");
        })
        .await?;

    // Case-insensitive, as `users.email` (the extension is there since `create_users_table`).
    if !sqlite {
        tx.query("ALTER TABLE email_verifications ALTER COLUMN email TYPE CITEXT").statement().await?;
    }
    Ok(())
}
