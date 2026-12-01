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
    /// The release key updates must be signed with; `None`: updates are refused.
    pub release_key: Option<Vec<u8>>,
    /// The version it reports. The binary's own, except the fake driver's after an update.
    pub version: std::sync::Arc<std::sync::Mutex<String>>,
    /// Set once the panel sent a config: a freshly installed version has proven itself.
    pub update_committed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What the `fake` driver was asked to do instead of restarting or rebooting.
    pub fake_actions: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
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
            fake_actions: std::sync::Arc::default(),
            release_key: crate::update::built_in_key(),
            version: std::sync::Arc::new(std::sync::Mutex::new(env!("CARGO_PKG_VERSION").to_owned())),
            update_committed: std::sync::Arc::default(),
        }
    }

    /// Trust `key` for updates instead of the built-in one (tests).
    #[must_use]
    pub fn with_release_key(mut self, key: Vec<u8>) -> Self {
        self.release_key = Some(key);
        self
    }

    /// The version it reports.
    pub fn version(&self) -> String {
        self.version.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Restart the agent: exit, and systemd or launchd starts it again (both units restart
    /// it always). WireGuard stays up meanwhile. The fake driver only notes it.
    pub fn restart_agent(&self) {
        match self.mode {
            Mode::System => {
                tracing::warn!("restarting: asked by the panel");
                std::process::exit(0);
            }
            Mode::Fake => {
                self.fake_actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push("restart_agent");
            }
        }
    }

    /// Reboot the machine. The fake driver only notes it.
    pub async fn reboot(&self) {
        match self.mode {
            Mode::System => {
                tracing::warn!("rebooting: asked by the panel");
                let (program, args): (&str, &[&str]) =
                    if cfg!(target_os = "macos") { ("shutdown", &["-r", "now"]) } else { ("systemctl", &["reboot"]) };
                if let Err(e) = tokio::process::Command::new(program).args(args).status().await {
                    tracing::error!(error = %e, "reboot");
                }
            }
            Mode::Fake => {
                self.fake_actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push("reboot");
            }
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
