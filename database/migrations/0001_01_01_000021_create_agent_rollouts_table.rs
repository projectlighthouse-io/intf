use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("agent_rollouts", |table| {
            table.id();
            table.string("version");
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table
                .enumeration("status", ["pending", "updating", "done", "rolled_back", "failed"])
                .default("pending")
                .index();
            table.big_integer("position");
            table.big_integer("started_at").nullable();
            table.big_integer("finished_at").nullable();
            table.text("error").nullable();
            table.foreign_id("created_by").references("users").restrict_on_delete();
            table.timestamp("created_at");

            table.unique(["version", "machine_id"]);
            table.check("agent_rollouts_version_check", db::raw!("LENGTH(version) BETWEEN 1 AND 64"));
        })
        .await
}
