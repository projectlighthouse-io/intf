use laravel::db::{self, AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("pools", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("team_id").constrained().restrict_on_delete();
            table.string("name");
            table.string("slug");
            table.text("description").nullable();
            table.string("mesh_cidr");
            table.integer("wg_port").default(51820);
            table.big_integer("keepalive_secs").default(25);
            // References `machines`, which references `pools`: its foreign key is added by
            // `create_machines_table`.
            table.foreign_id("hub_machine_id").nullable();
            table.big_integer("keys_rotated_at").nullable();
            table.timestamp("created_at");
            // Unix seconds, like intf's other non-Laravel times.
            table.big_integer("deleted_at").nullable();
            table.enumeration("access_mode", ["allow_all", "default_deny"]).default("allow_all");
            table.integer("log_retention_days").default(7);

            table.check("pools_name_check", db::raw!("LENGTH(name) BETWEEN 1 AND 63"));
            table.check("pools_slug_check", db::raw!("LENGTH(slug) BETWEEN 1 AND 63"));
            table.check("pools_wg_port_check", col("wg_port").between(1, 65535));
            table.check("pools_keepalive_secs_check", col("keepalive_secs").between(1, 3600));
            table.check("pools_log_retention_days_check", col("log_retention_days").between(1, 365));
        })
        .await?;

    // A slug is unique among the team's pools that aren't deleted: a partial index, which the
    // schema builder can't write.
    tx.query("CREATE UNIQUE INDEX pools_team_id_slug_unique ON pools (team_id, slug) WHERE deleted_at IS NULL")
        .statement()
        .await?;
    Ok(())
}
