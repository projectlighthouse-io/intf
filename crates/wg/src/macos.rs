//! WireGuard on macOS: `wireguard-go` makes a `utun` interface, `wg` configures it, and
//! `ifconfig`/`route` give it the mesh address. Needs root. `brew install wireguard-go
//! wireguard-tools`.
//!
//! `wireguard-go` writes the `utunN` it got to `/var/run/wireguard/intf0.name`. `wg` only
//! knows the real name, so every `wg` command uses the `utunN` read from that file (what
//! `wg-quick` does too).

use crate::{
    Error, PrivateKey, WireGuard,
    linux::{INTERFACE, Run, System, parse_dump, wg_config},
};

const RUN_DIR: &str = "/var/run/wireguard";
const MTU: &str = "1420";

fn name_file() -> String {
    format!("{RUN_DIR}/{INTERFACE}.name")
}

/// The userspace backend.
#[derive(Debug, Clone, Default)]
pub struct MacOs<R = System> {
    run: R,
}

impl MacOs {
    /// Running real commands.
    pub fn new() -> Self {
        Self { run: System }
    }
}

impl<R: Run> MacOs<R> {
    /// With another runner (tests).
    pub fn with_runner(run: R) -> Self {
        Self { run }
    }

    /// The `utunN` behind `intf0`, if `wireguard-go` is running it.
    async fn utun(&self) -> Result<String, Error> {
        let utun = self.run.run("cat", &[&name_file()], None).await?.trim().to_owned();
        self.run.run("wg", &["show", &utun], None).await?;
        Ok(utun)
    }

    /// The running interface, or a new `wireguard-go`. It returns as soon as it forks; the
    /// interface, its name file and control socket come a moment later (waits up to 5 s).
    async fn up(&self) -> Result<String, Error> {
        if let Ok(utun) = self.utun().await {
            return Ok(utun);
        }
        self.run.run("mkdir", &["-p", RUN_DIR], None).await?;
        let env = format!("WG_TUN_NAME_FILE={}", name_file());
        self.run.run("env", &[&env, "wireguard-go", "utun"], None).await?;
        let mut last = None;
        for _ in 0..50 {
            match self.utun().await {
                Ok(utun) => return Ok(utun),
                Err(e) => last = Some(e),
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Err(last.unwrap_or_else(|| Error::Parse("wireguard-go never came up".into())))
    }
}

impl<R: Run> WireGuard for MacOs<R> {
    async fn apply(&self, key: &PrivateKey, config: &proto::Config) -> Result<(), Error> {
        let utun = self.up().await?;
        self.run.run("wg", &["syncconf", &utun, "/dev/stdin"], Some(&wg_config(key, config))).await?;

        let ip = config.address.addr().to_string();
        let current = self.run.run("ifconfig", &[&utun], None).await?;
        if !current.split_whitespace().any(|w| w == ip) {
            self.run.run("ifconfig", &[&utun, "inet", &ip, &ip, "alias"], None).await?;
            let net = config.address.trunc().to_string();
            self.run.run("route", &["-q", "-n", "add", "-inet", &net, "-interface", &utun], None).await?;
        }
        self.run.run("ifconfig", &[&utun, "mtu", MTU, "up"], None).await?;
        if config.forward {
            self.run.run("sysctl", &["-w", "net.inet.ip.forwarding=1"], None).await?;
        }
        Ok(())
    }

    async fn status(&self) -> Result<Vec<proto::PeerStatus>, Error> {
        let utun = self.utun().await?;
        parse_dump(&self.run.run("wg", &["show", &utun, "dump"], None).await?)
    }

    async fn down(&self) -> Result<(), Error> {
        // Removing the control socket makes wireguard-go exit and drop the interface.
        let utun = self.run.run("cat", &[&name_file()], None).await?.trim().to_owned();
        self.run.run("rm", &["-f", &format!("{RUN_DIR}/{utun}.sock"), &name_file()], None).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Record {
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Run for Record {
        async fn run(&self, program: &str, args: &[&str], _stdin: Option<&str>) -> Result<String, Error> {
            let command = format!("{program} {}", args.join(" "));
            let mut log = self.log.lock().expect("lock");
            log.push(command.clone());
            let started = log.iter().any(|c| c.contains("wireguard-go"));
            let cats = log.iter().filter(|c| c.starts_with("cat ")).count();
            drop(log);
            match (program, args) {
                // No name file until wireguard-go runs, and not on its first look after.
                ("cat", _) if !started || cats < 3 => Err(Error::Command { command, stderr: "No such file".into() }),
                ("cat", _) => Ok("utun7\n".into()),
                ("ifconfig", [_]) => Ok("utun7: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1420\n".into()),
                _ => Ok(String::new()),
            }
        }
    }

    #[tokio::test]
    async fn first_apply_starts_wireguard_go_and_routes_the_mesh() {
        let rec = Record::default();
        let config = proto::Config {
            address: "10.80.1.3/24".parse().expect("net"),
            listen_port: 51820,
            forward: false,
            peers: vec![],
            firewall: None,
        };
        let key = PrivateKey::generate().expect("rng");
        MacOs::with_runner(rec.clone()).apply(&key, &config).await.expect("apply");
        let log = rec.log.lock().expect("lock").clone();
        assert_eq!(
            log,
            [
                "cat /var/run/wireguard/intf0.name",
                "mkdir -p /var/run/wireguard",
                "env WG_TUN_NAME_FILE=/var/run/wireguard/intf0.name wireguard-go utun",
                "cat /var/run/wireguard/intf0.name",
                "cat /var/run/wireguard/intf0.name",
                "wg show utun7",
                "wg syncconf utun7 /dev/stdin",
                "ifconfig utun7",
                "ifconfig utun7 inet 10.80.1.3 10.80.1.3 alias",
                "route -q -n add -inet 10.80.1.0/24 -interface utun7",
                "ifconfig utun7 mtu 1420 up",
            ]
        );
        assert!(!log.iter().any(|c| c.contains(&key.to_base64())), "key never on a command line");
    }

    #[tokio::test]
    async fn later_applies_reuse_the_running_interface() {
        let rec = Record::default();
        let config = proto::Config {
            address: "10.80.1.3/24".parse().expect("net"),
            listen_port: 51820,
            forward: false,
            peers: vec![],
            firewall: None,
        };
        let key = PrivateKey::generate().expect("rng");
        let wg = MacOs::with_runner(rec.clone());
        wg.apply(&key, &config).await.expect("first");
        wg.apply(&key, &config).await.expect("second");
        let starts = rec.log.lock().expect("lock").iter().filter(|c| c.contains("wireguard-go")).count();
        assert_eq!(starts, 1, "one wireguard-go, however often the config changes");
    }
}
