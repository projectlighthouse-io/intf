use laravel::db::{AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("machine_metrics", |table| {
            table.id();
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table.big_integer("recorded_at").index();
            table.double("cpu_pct").nullable();
            table.double("load_1m").nullable();
            table.big_integer("mem_used_bytes").nullable();
            table.big_integer("disk_used_bytes").nullable();
            table.double("temp_c").nullable();
            table.big_integer("swap_used_bytes").nullable();
            table.big_integer("net_rx_bytes").nullable();
            table.big_integer("net_tx_bytes").nullable();

            table.unique(["machine_id", "recorded_at"]);
            table.check("machine_metrics_cpu_pct_check", col("cpu_pct").between(0, 100));
            table.check("machine_metrics_load_1m_check", col("load_1m").ge(0));
            for column in ["mem_used_bytes", "disk_used_bytes", "net_rx_bytes", "net_tx_bytes"] {
                table.check(format!("machine_metrics_{column}_check"), col(column).ge(0));
            }
        })
        .await?;

    tx.schema()
        .create("metric_rollups", |table| {
            table.id();
            table.foreign_id("machine_id").constrained().restrict_on_delete();
            table.enumeration("size", ["minute", "hour"]);
            // Start of the minute or hour, unix seconds.
            table.big_integer("bucket_at");
            table.double("cpu_avg").nullable();
            table.double("cpu_max").nullable();
            table.big_integer("mem_used_avg").nullable();
            table.big_integer("disk_used_max").nullable();
            // Bytes moved during the bucket.
            table.big_integer("net_rx_bytes").nullable();
            table.big_integer("net_tx_bytes").nullable();

            table.unique(["machine_id", "size", "bucket_at"]);
            table.index(["size", "bucket_at"]);
        })
        .await
}
