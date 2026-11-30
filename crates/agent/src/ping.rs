//! ICMP ping through the system `ping` (it has the privileges; we don't need raw sockets).

use std::{net::IpAddr, time::Duration};

/// Ping `target` `count` times, 0.2 s apart.
pub async fn system(target: IpAddr, count: u8) -> Vec<Option<f64>> {
    // `-W` is seconds on Linux, milliseconds on macOS.
    let wait = if cfg!(target_os = "macos") { "2000" } else { "2" };
    let count_arg = count.to_string();
    let target_arg = target.to_string();
    let run = tokio::process::Command::new("ping")
        .args(["-n", "-c", &count_arg, "-i", "0.2", "-W", wait, &target_arg])
        .kill_on_drop(true)
        .output();
    let limit = Duration::from_secs(u64::from(count) + 3);
    let out = match tokio::time::timeout(limit, run).await {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "running ping");
            String::new()
        }
        Err(_) => String::new(),
    };
    parse(&out, count)
}

/// One entry per packet: the times `ping` printed, then `None` for the lost ones.
fn parse(out: &str, count: u8) -> Vec<Option<f64>> {
    let mut replies: Vec<Option<f64>> = out
        .lines()
        .filter_map(|l| l.split("time=").nth(1))
        .filter_map(|t| t.trim_end_matches(" ms").trim().parse().ok())
        .map(Some)
        .take(usize::from(count))
        .collect();
    replies.resize(usize::from(count), None);
    replies
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_linux_and_macos_output() {
        let linux = "PING 10.80.1.1 (10.80.1.1) 56(84) bytes of data.\n\
                     64 bytes from 10.80.1.1: icmp_seq=1 ttl=64 time=0.412 ms\n\
                     64 bytes from 10.80.1.1: icmp_seq=3 ttl=64 time=1.20 ms\n";
        assert_eq!(super::parse(linux, 3), [Some(0.412), Some(1.2), None]);
        let mac = "64 bytes from 10.80.1.1: icmp_seq=0 ttl=64 time=3.051 ms\n";
        assert_eq!(super::parse(mac, 1), [Some(3.051)]);
        assert_eq!(super::parse("", 2), [None, None]);
    }
}
