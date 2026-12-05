use laravel::db::{self, AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let sqlite = tx.driver() == Driver::Sqlite;

    tx.schema()
        .create("access_rules", |table| {
            table.id();
            table.uuid("uuid").unique();
            table.foreign_id("pool_id").index().constrained().restrict_on_delete();
            table.string("name");
            table.enumeration("from_kind", ["any_machine", "machine", "label"]);
            table.foreign_id("from_machine_id").nullable().references("machines").restrict_on_delete();
            table.string("from_label").nullable();
            table.enumeration("to_kind", ["any_machine", "machine", "label"]);
            table.foreign_id("to_machine_id").nullable().references("machines").restrict_on_delete();
            table.string("to_label").nullable();
            table.enumeration("protocol", ["tcp", "udp", "icmp", "any"]);
            table.jsonb("ports").default("[]");
            table.boolean("enabled").default(true);
            table.foreign_id("created_by").references("users").restrict_on_delete();
            table.timestamp("created_at");
            table.timestamp("updated_at");

            table.check("access_rules_name_check", db::raw!("LENGTH(name) BETWEEN 1 AND 63"));
            table.check("access_rules_from_label_check", db::raw!("LENGTH(from_label) BETWEEN 1 AND 63"));
            table.check("access_rules_to_label_check", db::raw!("LENGTH(to_label) BETWEEN 1 AND 63"));
            // Each side names a machine exactly when its kind is `machine`, a label exactly when
            // it's `label`.
            for side in ["from", "to"] {
                let (kind, machine, label) =
                    (format!("{side}_kind"), format!("{side}_machine_id"), format!("{side}_label"));
                table.check(
                    format!("access_rules_{side}_machine_check"),
                    (col(&kind).eq("machine") & col(&machine).is_not_null())
                        | (col(&kind).ne("machine") & col(&machine).is_null()),
                );
                table.check(
                    format!("access_rules_{side}_label_presence_check"),
                    (col(&kind).eq("label") & col(&label).is_not_null())
                        | (col(&kind).ne("label") & col(&label).is_null()),
                );
            }
            table.check(
                "access_rules_ports_check",
                if sqlite {
                    db::raw!("JSON_VALID(ports) AND JSON_TYPE(ports) = 'array'")
                } else {
                    db::raw!("JSONB_TYPEOF(ports) = 'array'")
                },
            );
            if sqlite {
                table.check("access_rules_enabled_check", col("enabled").is_in([0, 1]));
            }
        })
        .await?;

    tx.schema()
        .create("firewall_states", |table| {
            table.foreign_id("machine_id").primary().constrained().restrict_on_delete();
            table.big_integer("rules_version");
            table.big_integer("applied_at").nullable();
            table.text("error").nullable();
            table.big_integer("dropped_packets").default(0);
            table.timestamp("updated_at");

            table.check("firewall_states_dropped_packets_check", col("dropped_packets").ge(0));
        })
        .await
}
