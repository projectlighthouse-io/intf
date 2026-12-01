//! Load and hardware facts, read from the machine through one [`Source`] per kind of host:
//! [`Proc`] reads Linux `/proc`, [`Darwin`] asks macOS's own tools (`sysctl`, `vm_stat`,
//! `iostat`, `df`), [`Fake`] returns fixed numbers. A value a source can't read is `None`,
//! and the panel shows it as "—".

use std::{
    process::Command,
    sync::{Arc, Mutex},
};

use wg::DriverName;

/// Where metrics and facts come from. Calls may block (they read files or run commands), so
/// [`Sampler`] runs them off the async runtime.
pub trait Source: Send {
    /// Load now. CPU use covers the time since the previous call where the source keeps state.
    fn sample(&mut self) -> proto::Metrics;
    /// Hardware and OS.
    fn facts(&self) -> proto::Facts;
    /// Bytes received and sent so far on the machine's own interfaces (counters).
    fn net(&self) -> Option<(u64, u64)> {
        None
    }
}

/// The source for a driver: the same config name that picks WireGuard.
pub fn source(driver: DriverName) -> Box<dyn Source> {
    match driver {
        DriverName::Linux => Box::new(Proc::new()),
        DriverName::MacOs => Box::new(Darwin),
        DriverName::Fake => Box::new(Fake::default()),
    }
}

/// Samples a [`Source`] at each heartbeat. Network counters become the bytes moved since
/// the previous sample.
pub struct Sampler {
    source: Arc<Mutex<Box<dyn Source>>>,
    prev_net: Option<(u64, u64)>,
}

impl Sampler {
    pub(crate) fn new(source: Box<dyn Source>) -> Self {
        Self { source: Arc::new(Mutex::new(source)), prev_net: None }
    }

    /// A sample now.
    pub async fn sample(&mut self) -> proto::Metrics {
        let source = Arc::clone(&self.source);
        let sampled =
            tokio::task::spawn_blocking(move || source.lock().map(|mut s| (s.sample(), s.net())).unwrap_or_default());
        let (mut m, net) = sampled.await.unwrap_or_default();
        if let (Some((rx0, tx0)), Some((rx1, tx1))) = (self.prev_net, net) {
            // A counter that went backwards was reset (interface replaced): count from zero.
            m.net_rx_bytes = Some(if rx1 >= rx0 { rx1 - rx0 } else { rx1 });
            m.net_tx_bytes = Some(if tx1 >= tx0 { tx1 - tx0 } else { tx1 });
        }
        self.prev_net = net;
        m
    }

    /// Hardware and OS.
    pub async fn facts(&self) -> proto::Facts {
        let source = Arc::clone(&self.source);
        let read = tokio::task::spawn_blocking(move || source.lock().map(|s| s.facts()).unwrap_or_default());
        read.await.unwrap_or_default()
    }
}

/// Fixed numbers, touching nothing.
#[derive(Default)]
pub struct Fake {
    ticks: std::sync::atomic::AtomicU64,
}

impl Source for Fake {
    fn sample(&mut self) -> proto::Metrics {
        proto::Metrics {
            cpu_pct: Some(12.5),
            load_1m: Some(0.4),
            mem_used_bytes: Some(512 << 20),
            disk_used_bytes: Some(8 << 30),
            temp_c: Some(48.0),
            swap_used_bytes: Some(0),
            net_rx_bytes: None,
            net_tx_bytes: None,
        }
    }

    fn net(&self) -> Option<(u64, u64)> {
        // Counters that grow by 1 KB in and 2 KB out between any two samples.
        let n = self.ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some((n * 1024, n * 2048))
    }

    fn facts(&self) -> proto::Facts {
        proto::Facts {
            arch: Some(std::env::consts::ARCH.to_owned()),
            os: Some("Fake OS".to_owned()),
            kernel: None,
            cpu_cores: Some(4),
            memory_bytes: Some(4 << 30),
            disk_bytes: Some(64 << 30),
            booted_at: Some(1_700_000_000),
        }
    }
}

/// Linux: `/proc`, `/sys` and `df`. CPU use needs two samples; this keeps the previous one.
pub struct Proc {
    prev_cpu: Option<(u64, u64)>,
}

impl Proc {
    /// Reads the CPU counters once now, so the first sample already has a CPU figure.
    pub fn new() -> Self {
        Self { prev_cpu: read("/proc/stat").and_then(|s| cpu_times(&s)) }
    }
}

impl Default for Proc {
    fn default() -> Self {
        Self::new()
    }
}

impl Source for Proc {
    fn sample(&mut self) -> proto::Metrics {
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
        let meminfo = read("/proc/meminfo");
        proto::Metrics {
            cpu_pct,
            load_1m: read("/proc/loadavg").and_then(|l| l.split_whitespace().next()?.parse().ok()),
            mem_used_bytes: meminfo.as_deref().and_then(mem_used),
            swap_used_bytes: meminfo.as_deref().and_then(swap_used),
            disk_used_bytes: disk("/").map(|d| d.used),
            temp_c: read("/sys/class/thermal/thermal_zone0/temp")
                .and_then(|t| t.trim().parse::<f64>().ok())
                .map(|m| m / 1000.0),
            net_rx_bytes: None,
            net_tx_bytes: None,
        }
    }

    fn net(&self) -> Option<(u64, u64)> {
        read("/proc/net/dev").map(|d| proc_net(&d))
    }

    fn facts(&self) -> proto::Facts {
        proto::Facts {
            arch: Some(std::env::consts::ARCH.to_owned()),
            os: read("/etc/os-release").and_then(|r| pretty_name(&r)).or_else(|| Some("Linux".to_owned())),
            kernel: read("/proc/sys/kernel/osrelease").map(|k| k.trim().to_owned()),
            cpu_cores: cores(),
            memory_bytes: read("/proc/meminfo").and_then(|m| meminfo_kb(&m, "MemTotal:")).map(|kb| kb * 1024),
            disk_bytes: disk("/").map(|d| d.total),
            booted_at: read("/proc/stat").and_then(|s| btime(&s)),
        }
    }
}

/// macOS, through its command-line tools (no FFI: the workspace forbids `unsafe`).
pub struct Darwin;

/// The data volume: on macOS `/` is the small read-only system volume.
const DARWIN_DATA: &str = "/System/Volumes/Data";

impl Source for Darwin {
    fn sample(&mut self) -> proto::Metrics {
        // ponytail: iostat measures CPU over the last second, not since the previous heartbeat;
        // host_statistics would need FFI.
        let (cpu_pct, load_1m) = run("iostat", &["-n", "0", "-c", "2", "-w", "1"]).and_then(|o| iostat(&o)).unzip();
        proto::Metrics {
            cpu_pct,
            load_1m,
            mem_used_bytes: run("vm_stat", &[]).and_then(|o| vm_used(&o)),
            disk_used_bytes: disk(DARWIN_DATA).map(|d| d.used),
            temp_c: None,
            swap_used_bytes: run("sysctl", &["-n", "vm.swapusage"]).and_then(|o| swapusage(&o)),
            net_rx_bytes: None,
            net_tx_bytes: None,
        }
    }

    fn net(&self) -> Option<(u64, u64)> {
        run("netstat", &["-ibn"]).map(|o| netstat(&o))
    }

    fn facts(&self) -> proto::Facts {
        let sysctl = |name: &str| run("sysctl", &["-n", name]).map(|v| v.trim().to_owned());
        proto::Facts {
            arch: Some(std::env::consts::ARCH.to_owned()),
            os: Some(sysctl("kern.osproductversion").map_or_else(|| "macOS".to_owned(), |v| format!("macOS {v}"))),
            kernel: sysctl("kern.osrelease"),
            cpu_cores: cores(),
            memory_bytes: sysctl("hw.memsize").and_then(|m| m.parse().ok()),
            disk_bytes: disk(DARWIN_DATA).map(|d| d.total),
            booted_at: sysctl("kern.boottime").and_then(|b| boottime(&b)),
        }
    }
}

/// Interfaces left out of the network totals: loopback, and the mesh itself (its traffic
/// already crosses a physical interface).
fn skip_interface(name: &str) -> bool {
    name.starts_with("lo") || name.starts_with("utun") || name.starts_with("wg") || name == wg::linux::INTERFACE
}

/// Received and sent bytes summed over `/proc/net/dev`.
fn proc_net(dev: &str) -> (u64, u64) {
    dev.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(name, _)| !skip_interface(name.trim()))
        .filter_map(|(_, rest)| {
            let f: Vec<u64> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
            Some((*f.first()?, *f.get(8)?))
        })
        .fold((0, 0), |(rx, tx), (r, t)| (rx + r, tx + t))
}

/// Received and sent bytes summed over `netstat -ibn`'s link rows (counted from the right:
/// the address column is empty for some interfaces).
fn netstat(out: &str) -> (u64, u64) {
    out.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let name = f.first()?.trim_end_matches('*');
            if !f.get(2)?.starts_with("<Link#") || skip_interface(name) || f.len() < 8 {
                return None;
            }
            Some((f[f.len() - 5].parse::<u64>().ok()?, f[f.len() - 2].parse::<u64>().ok()?))
        })
        .fold((0, 0), |(rx, tx), (r, t)| (rx + r, tx + t))
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// A command's stdout, if it ran and succeeded.
fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn cores() -> Option<u32> {
    std::thread::available_parallelism().ok().and_then(|n| u32::try_from(n.get()).ok())
}

/// `(idle, total)` jiffies from the `cpu` line of `/proc/stat`.
fn cpu_times(stat: &str) -> Option<(u64, u64)> {
    let fields: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).filter_map(|f| f.parse().ok()).collect();
    // idle + iowait count as idle.
    let idle = fields.get(3)? + fields.get(4).copied().unwrap_or(0);
    Some((idle, fields.iter().sum()))
}

/// A `Key:   123 kB` value from `/proc/meminfo`, in kB.
fn meminfo_kb(meminfo: &str, key: &str) -> Option<u64> {
    meminfo.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse().ok()
}

/// `MemTotal - MemAvailable`, in bytes.
fn mem_used(meminfo: &str) -> Option<u64> {
    Some(meminfo_kb(meminfo, "MemTotal:")?.saturating_sub(meminfo_kb(meminfo, "MemAvailable:")?) * 1024)
}

/// `SwapTotal - SwapFree`, in bytes.
fn swap_used(meminfo: &str) -> Option<u64> {
    Some(meminfo_kb(meminfo, "SwapTotal:")?.saturating_sub(meminfo_kb(meminfo, "SwapFree:")?) * 1024)
}

/// Boot time from the `btime` line of `/proc/stat`.
fn btime(stat: &str) -> Option<i64> {
    stat.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()
}

/// `total = 2048.00M  used = 1234.50M  free = 813.50M  (encrypted)` → used bytes.
fn swapusage(out: &str) -> Option<u64> {
    let used = out.split("used = ").nth(1)?.split_whitespace().next()?;
    let (n, unit) = used.split_at(used.len().checked_sub(1)?);
    let scale: f64 = match unit {
        "K" => 1024.0,
        "M" => 1024.0 * 1024.0,
        "G" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // non-negative, far below u64::MAX
    Some((n.parse::<f64>().ok()? * scale) as u64)
}

/// `{ sec = 1700000000, usec = 12345 } Thu Nov 30 …` → the seconds.
fn boottime(out: &str) -> Option<i64> {
    out.split("sec = ").nth(1)?.split(',').next()?.trim().parse().ok()
}

/// `PRETTY_NAME` from `/etc/os-release`.
fn pretty_name(release: &str) -> Option<String> {
    release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_owned())
}

/// Size and use of one filesystem.
struct Disk {
    total: u64,
    used: u64,
}

/// From `df -kP <path>`.
fn disk(path: &str) -> Option<Disk> {
    run("df", &["-kP", path]).and_then(|o| df(&o))
}

fn df(out: &str) -> Option<Disk> {
    let mut cols = out.lines().nth(1)?.split_whitespace().skip(1);
    let total: u64 = cols.next()?.parse().ok()?;
    let used: u64 = cols.next()?.parse().ok()?;
    Some(Disk { total: total * 1024, used: used * 1024 })
}

/// CPU busy % and the 1-minute load from the last line of `iostat -n 0 -c 2`
/// (`us sy id 1m 5m 15m`; the first line averages since boot).
fn iostat(out: &str) -> Option<(f64, f64)> {
    let cols: Vec<f64> = out.lines().last()?.split_whitespace().filter_map(|c| c.parse().ok()).collect();
    match cols[..] {
        [_, _, idle, load, ..] => Some(((100.0 - idle).clamp(0.0, 100.0), load)),
        _ => None,
    }
}

/// Memory in use the way Activity Monitor counts it: active + wired + compressed pages.
fn vm_used(out: &str) -> Option<u64> {
    let page: u64 = out.lines().next()?.split("page size of ").nth(1)?.split_whitespace().next()?.parse().ok()?;
    let pages = |key: &str| -> Option<u64> {
        out.lines().find(|l| l.starts_with(key))?.split(':').nth(1)?.trim().trim_end_matches('.').parse().ok()
    };
    let used =
        pages("Pages active:")? + pages("Pages wired down:")? + pages("Pages occupied by compressor:").unwrap_or(0);
    Some(used * page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_parsing() {
        assert_eq!(cpu_times("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1"), Some((850, 1000)));
        assert_eq!(mem_used("MemTotal: 1000 kB\nMemAvailable: 400 kB\n"), Some(600 * 1024));
        assert_eq!(meminfo_kb("MemTotal:        8045016 kB\nMemFree: 1 kB", "MemTotal:"), Some(8_045_016));
        assert_eq!(swap_used("SwapTotal: 1000 kB\nSwapFree: 900 kB\n"), Some(100 * 1024));
        assert_eq!(btime("cpu 1 2\nbtime 1700000000\nprocesses 5\n"), Some(1_700_000_000));
        assert_eq!(
            pretty_name("ID=debian\nPRETTY_NAME=\"Debian GNU/Linux 12\"\n").as_deref(),
            Some("Debian GNU/Linux 12")
        );
    }

    #[test]
    fn darwin_parsing() {
        let io = "      cpu    load average\n us sy id   1m   5m   15m\n 15  9 76  11.15 16.64 10.09\n 17  9 75  2.50 16.64 10.09\n";
        assert_eq!(iostat(io), Some((25.0, 2.5)));
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 7354.\n\
                  Pages active: 100.\nPages wired down: 50.\nPages occupied by compressor: 10.\n";
        assert_eq!(vm_used(vm), Some(160 * 16384));
        assert_eq!(swapusage("total = 2048.00M  used = 1.50M  free = 2046.50M  (encrypted)"), Some(1_572_864));
        assert_eq!(boottime("{ sec = 1700000000, usec = 12345 } Thu Nov 30 10:00:00 2026"), Some(1_700_000_000));
        let d = df("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 2000 500 1500 25% /\n");
        assert!(d.is_some_and(|d| d.total == 2000 * 1024 && d.used == 500 * 1024));
    }

    #[test]
    fn network_counters_parse_without_loopback_or_mesh() {
        let dev = "Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes ...\n\
                       lo: 500 5 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n\
                     eth0: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n\
                    intf0: 300 3 0 0 0 0 0 0 400 4 0 0 0 0 0 0\n";
        assert_eq!(proc_net(dev), (1000, 2000));
        let ns = "Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes Coll\n\
                  lo0 16384 <Link#1> 10 0 900 10 0 900 0\n\
                  en0 1500 <Link#11> aa:bb:cc:dd:ee:ff 50 0 7000 40 0 3000 0\n\
                  en0 1500 192.168.1 192.168.1.10 50 - 7000 40 - 3000 -\n\
                  utun4 1380 <Link#20> 5 0 100 5 0 100 0\n";
        assert_eq!(netstat(ns), (7000, 3000));
    }

    #[tokio::test]
    async fn network_is_reported_as_bytes_since_the_last_sample() {
        let mut s = Sampler::new(source(DriverName::Fake));
        assert_eq!(s.sample().await.net_rx_bytes, None, "nothing to compare with yet");
        let m = s.sample().await;
        assert_eq!((m.net_rx_bytes, m.net_tx_bytes), (Some(1024), Some(2048)));
    }

    #[tokio::test]
    async fn fake_samples_are_fixed() {
        let mut s = Sampler::new(source(DriverName::Fake));
        assert_eq!(s.sample().await.cpu_pct, Some(12.5));
        assert_eq!(s.facts().await.os.as_deref(), Some("Fake OS"));
    }

    /// The real source for this OS answers with numbers, not `None`.
    #[cfg(target_os = "macos")]
    #[test]
    fn darwin_reads_this_mac() {
        let facts = Darwin.facts();
        assert!(facts.memory_bytes.is_some() && facts.kernel.is_some() && facts.disk_bytes.is_some());
        assert!(Darwin.sample().mem_used_bytes.is_some());
    }
}
