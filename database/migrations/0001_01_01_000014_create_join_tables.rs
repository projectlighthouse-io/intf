use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("join_tokens", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("pool_id").index().constrained().restrict_on_delete();
            table.string("name");
            table.string("prefix");
            // SHA-256 of the token.
            table.binary("token_hash").unique();
            table.enumeration("kind", ["single_use", "reusable"]).default("single_use");
            table.big_integer("max_uses").default(1);
            table.big_integer("use_count").default(0);
            table.jsonb("default_labels").default("[]");
            table.big_integer("expires_at");
            table.big_integer("revoked_at").nullable();
            table.foreign_id("created_by").references("users").restrict_on_delete();
            table.timestamp("created_at");

            table.check("join_tokens_name_check", db::raw!("LENGTH(name) BETWEEN 1 AND 100"));
            table.check("join_tokens_token_hash_check", db::raw!("LENGTH(token_hash) = 32"));
            table.check(
                "join_tokens_max_uses_check",
                col("max_uses").ge(1) & (col("kind").eq("reusable") | col("max_uses").eq(1)),
            );
            table.check("join_tokens_use_count_check", col("use_count").between(0, col("max_uses")));
            table.check(
                "join_tokens_default_labels_check",
                if sqlite {
                    db::raw!("JSON_VALID(default_labels) AND JSON_TYPE(default_labels) = 'array'")
                } else {
                    db::raw!("JSONB_TYPEOF(default_labels) = 'array'")
                },
            );
        })
        .await?;

    tx.schema()
        .create("join_attempts", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("join_token_id").index().constrained().restrict_on_delete();
            table.foreign_id("machine_id").nullable().index().constrained().restrict_on_delete();
            table.string("source_ip").nullable();
            table.jsonb("steps");
            table.jsonb("last_error").nullable();
            table.timestamp("created_at");

            if sqlite {
                table.check("join_attempts_steps_check", db::raw!("JSON_VALID(steps) AND JSON_TYPE(steps) = 'array'"));
                table.check("join_attempts_last_error_check", db::raw!("last_error IS NULL OR JSON_VALID(last_error)"));
            } else {
                table.check("join_attempts_steps_check", db::raw!("JSONB_TYPEOF(steps) = 'array'"));
            }
        })
        .await
}
