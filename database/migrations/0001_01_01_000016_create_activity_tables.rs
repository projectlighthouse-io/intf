use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("activity_events", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("team_id").constrained().restrict_on_delete();
            table.foreign_id("pool_id").nullable().constrained().restrict_on_delete();
            table.foreign_id("machine_id").nullable().constrained().restrict_on_delete();
            table.enumeration("actor_kind", ["user", "agent", "system"]);
            table.foreign_id("actor_user_id").nullable().references("users").restrict_on_delete();
            table.string("action");
            // A JSON object, kept as text on both databases.
            table.text("data").default("{}");
            table.string("ip").nullable();
            table.timestamp("created_at");

            table.index(["team_id", "created_at"]);
            table.index(["machine_id", "created_at"]);
            // A user acts exactly when the actor is a user; an agent acts for a machine.
            table.check(
                "activity_events_actor_user_check",
                (col("actor_kind").eq("user") & col("actor_user_id").is_not_null())
                    | (col("actor_kind").ne("user") & col("actor_user_id").is_null()),
            );
            table.check(
                "activity_events_agent_machine_check",
                col("actor_kind").ne("agent") | col("machine_id").is_not_null(),
            );
            table.check(
                "activity_events_data_check",
                if sqlite {
                    db::raw!("JSON_VALID(data) AND JSON_TYPE(data) = 'object'")
                } else {
                    db::raw!("JSONB_TYPEOF(data::JSONB) = 'object'")
                },
            );
        })
        .await?;

    tx.schema()
        .create("notifications", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("user_id").constrained().restrict_on_delete();
            table.foreign_id("activity_event_id").nullable().constrained().restrict_on_delete();
            table.text("title");
            table.text("body").nullable();
            table.text("link").nullable();
            table.big_integer("read_at").nullable();
            table.timestamp("created_at");
            table.enumeration("tone", ["ink", "ok", "warn", "danger"]).default("ink");

            table.index(["user_id", "read_at"]);
        })
        .await
}
