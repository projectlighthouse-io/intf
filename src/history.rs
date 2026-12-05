//! A machine's history for the charts: CPU, memory and network over 1 hour, 24 hours, 7
//! days or 30 days, from raw samples, minute rollups or hour rollups, averaged into evenly
//! spaced points. Missing buckets are left out, so the chart shows the gap.

use std::collections::BTreeMap;

use domain::{
    ids::MachineId,
    mesh::RollupSize,
    store::{MetricsStore, StoreResult},
    time::Timestamp,
};
use serde::{Deserialize, Serialize};

use crate::state::App;

/// How far back the charts look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "HistoryRange")]
pub enum Range {
    /// Raw samples, one point a minute.
    #[serde(rename = "1h")]
    Hour,
    /// Minute rollups, one point per 15 minutes.
    #[default]
    #[serde(rename = "24h")]
    Day,
    /// Hour rollups, one point an hour.
    #[serde(rename = "7d")]
    Week,
    /// Hour rollups, one point per 4 hours.
    #[serde(rename = "30d")]
    Month,
}

impl Range {
    fn span(self) -> i64 {
        match self {
            Self::Hour => 3600,
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
            Self::Month => 30 * 86_400,
        }
    }

    fn step(self) -> i64 {
        match self {
            Self::Hour => 60,
            Self::Day => 900,
            Self::Week => 3600,
            Self::Month => 4 * 3600,
        }
    }
}

/// One point on the charts.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct HistoryPoint {
    /// Start of the bucket, unix seconds.
    at: i64,
    /// Mean CPU busy, 0-100.
    cpu: Option<f64>,
    /// Mean memory in use, as a percentage of the machine's memory.
    mem_pct: Option<f64>,
    /// Bytes received per second, on average.
    rx_bps: Option<f64>,
    /// Bytes sent per second, on average.
    tx_bps: Option<f64>,
}

/// The charts' data.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct History {
    range: Range,
    /// Seconds between points.
    step_s: i64,
    /// The window, unix seconds.
    from: i64,
    to: i64,
    points: Vec<HistoryPoint>,
}

/// One row from whichever source, before bucketing.
struct Row {
    at: i64,
    cpu: Option<f64>,
    mem: Option<f64>,
    rx: Option<i64>,
    tx: Option<i64>,
}

#[derive(Default)]
struct Sums {
    cpu: (f64, u32),
    mem: (f64, u32),
    rx: Option<i64>,
    tx: Option<i64>,
}

#[allow(clippy::cast_precision_loss)] // byte counts and sample counts far below 2^52
fn bucket(rows: Vec<Row>, from: i64, step: i64, mem_total: Option<i64>) -> Vec<HistoryPoint> {
    let mut buckets: BTreeMap<i64, Sums> = BTreeMap::new();
    for r in rows {
        let b = buckets.entry(from + (r.at - from).div_euclid(step) * step).or_default();
        if let Some(c) = r.cpu {
            b.cpu = (b.cpu.0 + c, b.cpu.1 + 1);
        }
        if let Some(m) = r.mem {
            b.mem = (b.mem.0 + m, b.mem.1 + 1);
        }
        b.rx = r.rx.map(|x| x + b.rx.unwrap_or(0)).or(b.rx);
        b.tx = r.tx.map(|x| x + b.tx.unwrap_or(0)).or(b.tx);
    }
    let mean = |(sum, n): (f64, u32)| (n > 0).then(|| sum / f64::from(n));
    let round = |v: f64| (v * 10.0).round() / 10.0;
    buckets
        .into_iter()
        .map(|(at, s)| HistoryPoint {
            at,
            cpu: mean(s.cpu).map(round),
            mem_pct: mean(s.mem).and_then(|m| mem_total.filter(|t| *t > 0).map(|t| round(m * 100.0 / t as f64))),
            rx_bps: s.rx.map(|b| round(b as f64 / step as f64)),
            tx_bps: s.tx.map(|b| round(b as f64 / step as f64)),
        })
        .collect()
}

/// `machine`'s history over `range` up to `now`. `mem_total` turns memory into a percentage.
#[allow(clippy::cast_precision_loss)] // byte counts far below 2^52
pub async fn load(
    app: &App,
    machine: MachineId,
    mem_total: Option<i64>,
    range: Range,
    now: Timestamp,
) -> StoreResult<History> {
    let step = range.step();
    let to = now.0 - now.0.rem_euclid(step) + step;
    let from = to - range.span();
    let rows: Vec<Row> = match range {
        Range::Hour => app
            .store
            .metrics(machine, Timestamp(from))
            .await?
            .into_iter()
            .map(|s| Row {
                at: s.recorded_at.0,
                cpu: s.cpu_pct,
                mem: s.mem_used_bytes.map(|b| b.0 as f64),
                rx: s.net_rx_bytes.map(|b| b.0),
                tx: s.net_tx_bytes.map(|b| b.0),
            })
            .collect(),
        Range::Day | Range::Week | Range::Month => {
            let size = if range == Range::Day { RollupSize::Minute } else { RollupSize::Hour };
            app.store
                .rollups(machine, size, Timestamp(from))
                .await?
                .into_iter()
                .map(|r| Row {
                    at: r.bucket_at.0,
                    cpu: r.cpu_avg,
                    mem: r.mem_used_avg.map(|b| b.0 as f64),
                    rx: r.net_rx_bytes.map(|b| b.0),
                    tx: r.net_tx_bytes.map(|b| b.0),
                })
                .collect()
        }
    };
    Ok(History { range, step_s: step, from, to, points: bucket(rows, from, step, mem_total) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_average_into_buckets_and_bytes_become_rates() {
        let row = |at, cpu, mem, rx| Row { at, cpu: Some(cpu), mem: Some(mem), rx: Some(rx), tx: None };
        let points =
            bucket(vec![row(0, 10.0, 50.0, 60), row(30, 30.0, 150.0, 60), row(120, 50.0, 100.0, 0)], 0, 60, Some(200));
        assert_eq!(points.len(), 2, "the empty minute between is a gap");
        assert_eq!((points[0].at, points[0].cpu, points[0].mem_pct), (0, Some(20.0), Some(50.0)));
        assert_eq!((points[0].rx_bps, points[0].tx_bps), (Some(2.0), None));
        assert_eq!(points[1].at, 120);
    }

    #[test]
    fn ranges_parse_from_the_query() {
        #[derive(Deserialize)]
        struct Q {
            range: Range,
        }
        let q: Q = serde_json::from_str(r#"{"range":"7d"}"#).expect("range");
        assert_eq!(q.range, Range::Week);
    }
}
