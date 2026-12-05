use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("machines", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("pool_id").constrained().restrict_on_delete();
            table.string("name");
            table.enumeration("kind", ["linux", "mac", "raspberry_pi"]);
            table
                .enumeration("status", ["joining", "online", "offline", "join_failed", "removed"])
                .default("joining")
                .index();
            table.text("note").nullable();
            table.text("location").nullable();
            table.string("mesh_ip");
            table.string("wg_public_key").unique();
            table.big_integer("joined_at").nullable();
            table.big_integer("removed_at").nullable();
            table.foreign_id("created_by").nullable().references("users").restrict_on_delete();
            table.timestamp("created_at");
            // SHA-256 of the agent's secret. NULLs don't collide in a unique index.
            table.binary("agent_secret_hash").nullable().unique();
            table.big_integer("maintenance_since").nullable();
            table.big_integer("maintenance_until").nullable();
            table.text("maintenance_note").nullable();
            table.boolean("isolated").default(false);

            table.check("machines_name_check", db::raw!("LENGTH(name) BETWEEN 1 AND 63"));
            table.check(
                "machines_agent_secret_hash_check",
                db::raw!("agent_secret_hash IS NULL OR LENGTH(agent_secret_hash) = 32"),
            );
            table.check("machines_maintenance_note_check", db::raw!("LENGTH(maintenance_note) <= 200"));
            if sqlite {
                table.check("machines_isolated_check", col("isolated").is_in([0, 1]));
            }
        })
        .await?;

    // Names and mesh addresses are unique among a pool's machines that aren't removed: partial
    // indexes, which the schema builder can't write.
    tx.query("CREATE UNIQUE INDEX machines_pool_id_name_unique ON machines (pool_id, name) WHERE removed_at IS NULL")
        .statement()
        .await?;
    tx.query(
        "CREATE UNIQUE INDEX machines_pool_id_mesh_ip_unique ON machines (pool_id, mesh_ip) WHERE removed_at IS NULL",
    )
    .statement()
    .await?;

    // The pool's hub, now that `machines` exists.
    tx.schema()
        .alter("pools", |table| {
            table.foreign(["hub_machine_id"]).references("machines", ["id"]).restrict_on_delete();
        })
        .await?;

    tx.schema()
        .create("machine_facts", |table| {
            table.foreign_id("machine_id").primary().constrained().restrict_on_delete();
            table.enumeration("arch", ["x86_64", "aarch64", "armv7"]).nullable();
            table.text("os").nullable();
            table.text("kernel").nullable();
            table.string("agent_version").nullable();
            table.integer("cpu_cores").nullable();
            table.big_integer("memory_bytes").nullable();
            table.big_integer("disk_bytes").nullable();
            table.big_integer("reported_at");
            table.jsonb("terminal_users").default("[]");
            table.big_integer("booted_at").nullable();

            table.check("machine_facts_cpu_cores_check", col("cpu_cores").gt(0));
            table.check("machine_facts_memory_bytes_check", col("memory_bytes").ge(0));
            table.check("machine_facts_disk_bytes_check", col("disk_bytes").ge(0));
            table.check(
                "machine_facts_terminal_users_check",
                if sqlite {
                    db::raw!("JSON_VALID(terminal_users) AND JSON_TYPE(terminal_users) = 'array'")
                } else {
                    db::raw!("JSONB_TYPEOF(terminal_users) = 'array'")
                },
            );
        })
        .await?;

    tx.schema()
        .create("machine_presence", |table| {
            table.foreign_id("machine_id").primary().constrained().restrict_on_delete();
            table.string("wg_endpoint").nullable();
            table.string("public_ip").nullable();
            table.boolean("behind_nat").default(true);
            table.big_integer("last_handshake_at").nullable();
            table.big_integer("last_seen_at").nullable();
            table.timestamp("updated_at");
            table.big_integer("offline_since").nullable();

            if sqlite {
                table.check("machine_presence_behind_nat_check", col("behind_nat").is_in([0, 1]));
            }
        })
        .await?;

    tx.schema()
        .create("machine_labels", |table| {
            table.id();
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table.string("label").index();

            table.unique(["machine_id", "label"]);
            table.check("machine_labels_label_check", db::raw!("LENGTH(label) BETWEEN 1 AND 63"));
        })
        .await?;

    tx.schema()
        .create("agent_connections", |table| {
            table.id();
            table.foreign_id("machine_id").index().constrained().restrict_on_delete();
            table.string("agent_version").nullable();
            table.string("remote_addr").nullable();
            table.big_integer("connected_at");
            table.big_integer("disconnected_at").nullable();
            table
                .enumeration(
                    "disconnect_reason",
                    ["agent_stopped", "network_lost", "server_restart", "replaced", "removed"],
                )
                .nullable();
        })
        .await
}
