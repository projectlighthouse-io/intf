//! `machine_metrics` and `metric_rollups`: health samples, and their minute and hour rollups.

use domain::{ids::MachineId, mesh::RollupSize, time::Timestamp, types::Bytes};
use laravel::model::model;

/// One health sample. The table's key is `(machine_id, recorded_at)`; `machine_id` stands
/// in for it (a key must be `Display`, and `Timestamp` isn't), so never find, update or
/// delete a `MachineMetric` by key.
#[model(table = "machine_metrics")]
pub(crate) struct MachineMetric {
    #[key]
    pub machine_id: i64,
    pub recorded_at: Timestamp,
    pub cpu_pct: Option<f64>,
    pub load_1m: Option<f64>,
    pub mem_used_bytes: Option<i64>,
    pub disk_used_bytes: Option<i64>,
    pub temp_c: Option<f64>,
    pub swap_used_bytes: Option<i64>,
    pub net_rx_bytes: Option<i64>,
    pub net_tx_bytes: Option<i64>,
}

/// A minute's or an hour's samples of one machine, summed up. The table's key is
/// `(machine_id, size, bucket_at)`; `machine_id` stands in for it, as for `MachineMetric`.
#[model(table = "metric_rollups")]
pub(crate) struct MetricRollup {
    #[key]
    pub machine_id: i64,
    pub size: RollupSize,
    pub bucket_at: Timestamp,
    pub cpu_avg: Option<f64>,
    pub cpu_max: Option<f64>,
    pub mem_used_avg: Option<i64>,
    pub disk_used_max: Option<i64>,
    pub net_rx_bytes: Option<i64>,
    pub net_tx_bytes: Option<i64>,
}

impl From<MachineMetric> for domain::mesh::MachineMetric {
    fn from(m: MachineMetric) -> Self {
        Self {
            machine_id: MachineId(m.machine_id),
            recorded_at: m.recorded_at,
            cpu_pct: m.cpu_pct,
            load_1m: m.load_1m,
            mem_used_bytes: m.mem_used_bytes.map(Bytes),
            disk_used_bytes: m.disk_used_bytes.map(Bytes),
            temp_c: m.temp_c,
            swap_used_bytes: m.swap_used_bytes.map(Bytes),
            net_rx_bytes: m.net_rx_bytes.map(Bytes),
            net_tx_bytes: m.net_tx_bytes.map(Bytes),
        }
    }
}

impl From<MetricRollup> for domain::mesh::MetricRollup {
    fn from(r: MetricRollup) -> Self {
        Self {
            bucket_at: r.bucket_at,
            cpu_avg: r.cpu_avg,
            cpu_max: r.cpu_max,
            mem_used_avg: r.mem_used_avg.map(Bytes),
            disk_used_max: r.disk_used_max.map(Bytes),
            net_rx_bytes: r.net_rx_bytes.map(Bytes),
            net_tx_bytes: r.net_tx_bytes.map(Bytes),
        }
    }
}
