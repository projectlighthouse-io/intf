use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("alert_channels", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("pool_id").index().constrained().restrict_on_delete();
            table.enumeration("kind", ["email", "discord", "slack", "ntfy", "webhook"]);
            table.string("name");
            // Encrypted with the app key.
            table.binary("config");
            table.big_integer("last_sent_at").nullable();
            table.big_integer("last_failed_at").nullable();
            table.text("last_error").nullable();
            table.foreign_id("created_by").references("users").restrict_on_delete();
            table.timestamp("created_at");
            table.big_integer("deleted_at").nullable();

            table.check("alert_channels_name_check", db::raw!("LENGTH(name) BETWEEN 1 AND 100"));
        })
        .await?;

    tx.schema()
        .create("alert_rules", |table| {
            table.id();
            table.foreign_id("pool_id").constrained().restrict_on_delete();
            table.enumeration(
                "kind",
                [
                    "machine_offline",
                    "machine_online",
                    "hub_unreachable",
                    "cpu_high",
                    "memory_high",
                    "disk_high",
                    "link_down",
                    "join_failed",
                    "firewall_failed",
                    "agent_outdated",
                    "machine_joined",
                ],
            );
            table.boolean("enabled");
            table.double("threshold_pct").nullable();
            table.big_integer("for_secs").default(0);
            table.timestamp("updated_at");

            table.unique(["pool_id", "kind"]);
            table.check("alert_rules_threshold_pct_check", col("threshold_pct").gt(0) & col("threshold_pct").le(100));
            table.check("alert_rules_for_secs_check", col("for_secs").between(0, 86400));
            if sqlite {
                table.check("alert_rules_enabled_check", col("enabled").is_in([0, 1]));
            }
        })
        .await?;

    tx.schema()
        .create("alert_rule_channels", |table| {
            table.foreign_id("alert_rule_id").constrained().restrict_on_delete();
            table.foreign_id("alert_channel_id").constrained().restrict_on_delete();

            table.primary(["alert_rule_id", "alert_channel_id"]);
        })
        .await?;

    tx.schema()
        .create("alert_states", |table| {
            table.id();
            table.foreign_id("alert_rule_id").constrained().restrict_on_delete();
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table.big_integer("opened_at");
            table.big_integer("closed_at").nullable();

            table.unique(["alert_rule_id", "machine_id", "opened_at"]);
        })
        .await?;
    // One open alert per rule and machine: a partial index, which the schema builder can't write.
    tx.query(
        "CREATE UNIQUE INDEX alert_states_open_unique ON alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL",
    )
    .statement()
    .await?;

    tx.schema()
        .create("alert_deliveries", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("alert_channel_id").constrained().restrict_on_delete();
            table.foreign_id("machine_id").nullable().constrained().restrict_on_delete();
            table.foreign_id("activity_event_id").nullable().index().constrained().restrict_on_delete();
            table.enumeration("event", ["opened", "closed", "test"]);
            table.text("title");
            table.text("body");
            table.text("link").nullable();
            table.enumeration("status", ["pending", "sending", "sent", "failed"]).default("pending");
            table.big_integer("attempts").default(0);
            table.big_integer("next_attempt_at");
            table.big_integer("claimed_until").nullable();
            table.text("last_error").nullable();
            table.timestamp("created_at");
            table.big_integer("sent_at").nullable();

            table.index(["status", "next_attempt_at"]);
            table.index(["alert_channel_id", "created_at"]);
            table.check("alert_deliveries_attempts_check", col("attempts").ge(0));
        })
        .await
}
