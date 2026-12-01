//! Everything the agent does to its machine, chosen by one config name: `linux` acts for
//! real on Linux, `macos` on a Mac; `fake` touches nothing (WireGuard in memory, pings that always answer, a terminal
//! that echoes). Never `fake` in production.

use std::net::IpAddr;

use wg::{Driver, DriverName};

use crate::{
    firewall::Firewall,
    metrics::{self, Sampler},
    ping, terminal,
};

/// The machine, as the agent acts on it.
#[derive(Clone)]
pub struct Host {
    /// WireGuard.
    pub wg: Driver,
    /// The mesh interface's firewall.
    pub firewall: Firewall,
    /// Log tailing and its spool.
    pub logs: crate::logs::Shipper,
    /// Real or fake effects for ping, terminal and metrics.
    pub mode: Mode,
    /// Unix users terminals may run as (`INTF_TERMINAL_USERS`). Empty: terminals off.
    pub terminal_users: Vec<String>,
    /// The config name it was made from; picks the metrics source too.
    pub driver: DriverName,
}

/// Real or fake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Act on the machine.
    System,
    /// Touch nothing.
    Fake,
}

impl Host {
    /// The host `driver` names, allowing terminals for `terminal_users`.
    pub fn new(driver: DriverName, terminal_users: Vec<String>) -> Self {
        let mode = match driver {
            DriverName::Linux | DriverName::MacOs => Mode::System,
            DriverName::Fake => Mode::Fake,
        };
        Self {
            wg: Driver::new(driver),
            firewall: Firewall::new(driver),
            logs: crate::logs::Shipper::new(mode, crate::logs::default_paths()),
            mode,
            terminal_users,
            driver,
        }
    }

    /// Ship files only from under `dirs` instead of the defaults.
    #[must_use]
    pub fn with_log_paths(mut self, dirs: Vec<std::path::PathBuf>) -> Self {
        self.logs = crate::logs::Shipper::new(self.mode, dirs);
        self
    }

    /// Ping `target` `count` times: round trip in ms per packet, `None` if lost.
    pub async fn ping(&self, target: IpAddr, count: u8) -> Vec<Option<f64>> {
        match self.mode {
            Mode::System => ping::system(target, count).await,
            Mode::Fake => (0..count).map(|i| Some(1.0 + f64::from(i) / 10.0)).collect(),
        }
    }

    /// A new metrics sampler.
    pub fn sampler(&self) -> Sampler {
        Sampler::new(metrics::source(self.driver))
    }

    /// Whether a terminal may run as `user`: on the allowlist, and a plain Unix name
    /// (so it can't smuggle options into `su`).
    pub fn may_open_terminal(&self, user: &str) -> bool {
        terminal::is_unix_name(user) && self.terminal_users.iter().any(|u| u == user)
    }
}

/// `"sam, root"` → `["sam", "root"]`, dropping anything that isn't a Unix user name.
pub fn parse_users(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|u| terminal::is_unix_name(u)).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_allowlist() {
        let host = Host::new(DriverName::Fake, parse_users("sam, root, -c evil, Bad"));
        assert_eq!(host.terminal_users, ["sam", "root"]);
        assert!(host.may_open_terminal("sam"));
        assert!(!host.may_open_terminal("nobody"));
        assert!(!host.may_open_terminal("-c evil"));
        assert!(Host::new(DriverName::Fake, vec![]).terminal_users.is_empty());
    }
}
