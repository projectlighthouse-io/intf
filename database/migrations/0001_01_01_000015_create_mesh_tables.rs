use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("mesh_links", |table| {
            table.id();
            table.foreign_id("pool_id").index().constrained().restrict_on_delete();
            table.foreign_id("machine_a_id").references("machines").restrict_on_delete();
            table.foreign_id("machine_b_id").references("machines").restrict_on_delete();
            table.enumeration("path", ["via_hub", "direct", "relayed"]);
            table.big_integer("last_handshake_at").nullable();
            table.double("latency_ms").nullable();
            table.big_integer("rx_bytes").default(0);
            table.big_integer("tx_bytes").default(0);
            table.timestamp("updated_at");

            table.unique(["machine_a_id", "machine_b_id"]);
            // One row per pair of machines, the lower id first.
            table.check("mesh_links_machines_check", col("machine_a_id").lt(col("machine_b_id")));
            table.check("mesh_links_latency_ms_check", col("latency_ms").ge(0));
            table.check("mesh_links_rx_bytes_check", col("rx_bytes").ge(0));
            table.check("mesh_links_tx_bytes_check", col("tx_bytes").ge(0));
        })
        .await?;

    tx.schema()
        .create("ping_runs", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("from_machine_id").nullable().references("machines").restrict_on_delete();
            table.foreign_id("to_machine_id").index().references("machines").restrict_on_delete();
            table.foreign_id("requested_by").references("users").restrict_on_delete();
            table.big_integer("sent");
            table.big_integer("received");
            table.double("avg_ms").nullable();
            table.timestamp("created_at");
            table.jsonb("replies").nullable();

            table.check("ping_runs_sent_check", col("sent").ge(0));
            table.check("ping_runs_received_check", col("received").between(0, col("sent")));
            table.check("ping_runs_avg_ms_check", col("avg_ms").ge(0));
            if sqlite {
                table.check("ping_runs_replies_check", db::raw!("replies IS NULL OR JSON_VALID(replies)"));
            }
        })
        .await?;

    tx.schema()
        .create("terminal_sessions", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("machine_id").index().constrained().restrict_on_delete();
            table.foreign_id("user_id").constrained().restrict_on_delete();
            table.string("unix_user");
            table.big_integer("started_at");
            table.big_integer("ended_at").nullable();
            table.enumeration("end_reason", ["closed", "idle_timeout", "disconnected", "machine_offline"]).nullable();

            table.check("terminal_sessions_unix_user_check", db::raw!("LENGTH(unix_user) BETWEEN 1 AND 32"));
        })
        .await
}
