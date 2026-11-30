//! What the agent reports about its machine. Best effort: a fact it can't read is `None`.

use std::net::IpAddr;

/// This machine's non-loopback addresses.
pub fn addresses() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|all| all.into_iter().filter(|i| !i.is_loopback()).map(|i| i.ip()).collect())
        .unwrap_or_default()
}

/// Hardware and OS.
pub fn collect() -> proto::Facts {
    proto::Facts {
        arch: Some(std::env::consts::ARCH.to_owned()),
        os: os_name(),
        kernel: read("/proc/sys/kernel/osrelease"),
        cpu_cores: std::thread::available_parallelism().ok().and_then(|n| u32::try_from(n.get()).ok()),
        memory_bytes: read("/proc/meminfo").and_then(|m| mem_total(&m)),
        disk_bytes: None,
    }
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

/// `PRETTY_NAME` from `/etc/os-release`, else the OS family.
fn os_name() -> Option<String> {
    let release = read("/etc/os-release").unwrap_or_default();
    let pretty = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_owned());
    pretty.or_else(|| Some(std::env::consts::OS.to_owned()))
}

/// `MemTotal: 8000000 kB` → bytes.
fn mem_total(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    #[test]
    fn meminfo() {
        assert_eq!(super::mem_total("MemTotal:        8045016 kB\nMemFree: 1 kB"), Some(8_045_016 * 1024));
        assert_eq!(super::mem_total("nothing"), None);
        assert!(super::collect().arch.is_some());
    }
}
