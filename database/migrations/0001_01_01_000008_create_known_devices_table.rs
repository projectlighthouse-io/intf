use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("known_devices", |table| {
            table.id();
            table.foreign_id("user_id").constrained().restrict_on_delete();
            table.string("device");
            table.big_integer("first_seen_at");

            table.unique(["user_id", "device"]);
            table.check("known_devices_device_check", db::raw!("LENGTH(device) BETWEEN 1 AND 100"));
        })
        .await
}
