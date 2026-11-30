//! Load at each heartbeat. Linux reads `/proc`; elsewhere a value it can't read is `None`.

use crate::host::Mode;

/// CPU use needs two samples; this keeps the previous one.
pub struct Sampler {
    mode: Mode,
    prev_cpu: Option<(u64, u64)>,
}

impl Sampler {
    pub(crate) fn new(mode: Mode) -> Self {
        Self { mode, prev_cpu: None }
    }

    /// A sample now.
    pub async fn sample(&mut self) -> proto::Metrics {
        if self.mode == Mode::Fake {
            return proto::Metrics {
                cpu_pct: Some(12.5),
                load_1m: Some(0.4),
                mem_used_bytes: Some(512 << 20),
                disk_used_bytes: Some(8 << 30),
                temp_c: Some(48.0),
            };
        }
        let cpu = read("/proc/stat").and_then(|s| cpu_times(&s));
        let cpu_pct = match (self.prev_cpu, cpu) {
            (Some((idle0, total0)), Some((idle1, total1))) if total1 > total0 => {
                let busy = (total1 - total0).saturating_sub(idle1.saturating_sub(idle0));
                #[allow(clippy::cast_precision_loss)] // jiffies: far below 2^52
                Some(busy as f64 * 100.0 / (total1 - total0) as f64)
            }
            _ => None,
        };
        self.prev_cpu = cpu;
        proto::Metrics {
            cpu_pct,
            load_1m: read("/proc/loadavg").and_then(|l| l.split_whitespace().next()?.parse().ok()),
            mem_used_bytes: read("/proc/meminfo").and_then(|m| mem_used(&m)),
            disk_used_bytes: disk_used().await,
            temp_c: read("/sys/class/thermal/thermal_zone0/temp")
                .and_then(|t| t.parse::<f64>().ok())
                .map(|m| m / 1000.0),
        }
    }
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// `(idle, total)` jiffies from the `cpu` line of `/proc/stat`.
fn cpu_times(stat: &str) -> Option<(u64, u64)> {
    let fields: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).filter_map(|f| f.parse().ok()).collect();
    // idle + iowait count as idle.
    let idle = fields.get(3)? + fields.get(4).copied().unwrap_or(0);
    Some((idle, fields.iter().sum()))
}

/// `MemTotal - MemAvailable`, in bytes.
fn mem_used(meminfo: &str) -> Option<u64> {
    let kb = |key: &str| meminfo.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse::<u64>().ok();
    Some(kb("MemTotal:")?.saturating_sub(kb("MemAvailable:")?) * 1024)
}

/// Used bytes on `/`, from `df -kP /`.
async fn disk_used() -> Option<u64> {
    let out = tokio::process::Command::new("df").args(["-kP", "/"]).output().await.ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let used_kb: u64 = text.lines().nth(1)?.split_whitespace().nth(2)?.parse().ok()?;
    Some(used_kb * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_parsing() {
        assert_eq!(cpu_times("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1"), Some((850, 1000)));
        assert_eq!(mem_used("MemTotal: 1000 kB\nMemAvailable: 400 kB\n"), Some(600 * 1024));
    }

    #[tokio::test]
    async fn fake_samples_are_fixed() {
        let mut s = Sampler::new(Mode::Fake);
        assert_eq!(s.sample().await.cpu_pct, Some(12.5));
    }
}
