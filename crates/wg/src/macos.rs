//! WireGuard on macOS: `wireguard-go` makes a `utun` interface, `wg` configures it, and
//! `ifconfig`/`route` give it the mesh address. Needs root. `brew install wireguard-go
//! wireguard-tools`.
//!
//! `wg` finds the userspace interface by name through `/var/run/wireguard/intf0.name`,
//! which `wireguard-go` writes; the same trick `wg-quick` uses.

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

    /// `wireguard-go` returns as soon as it forks; the interface, its name file and control
    /// socket come a moment later. Wait for `wg` to see it (up to 5 s).
    async fn wait_until_up(&self) -> Result<(), Error> {
        let mut last = None;
        for _ in 0..50 {
            match self.run.run("wg", &["show", INTERFACE], None).await {
                Ok(_) => return Ok(()),
                Err(e) => last = Some(e),
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Err(last.unwrap_or(Error::Parse("wireguard-go never came up".into())))
    }

    /// The `utunN` behind `intf0`.
    async fn utun(&self) -> Result<String, Error> {
        Ok(self.run.run("cat", &[&name_file()], None).await?.trim().to_owned())
    }
}

impl<R: Run> WireGuard for MacOs<R> {
    async fn apply(&self, key: &PrivateKey, config: &proto::Config) -> Result<(), Error> {
        if self.run.run("wg", &["show", INTERFACE], None).await.is_err() {
            self.run.run("mkdir", &["-p", RUN_DIR], None).await?;
            // Forks into the background once the interface is up.
            let env = format!("WG_TUN_NAME_FILE={}", name_file());
            self.run.run("env", &[&env, "wireguard-go", "utun"], None).await?;
            self.wait_until_up().await?;
        }
        self.run.run("wg", &["syncconf", INTERFACE, "/dev/stdin"], Some(&wg_config(key, config))).await?;

        let utun = self.utun().await?;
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
        parse_dump(&self.run.run("wg", &["show", INTERFACE, "dump"], None).await?)
    }

    async fn down(&self) -> Result<(), Error> {
        // Removing the control socket makes wireguard-go exit and drop the interface.
        let utun = self.utun().await?;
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
            let shows = log.iter().filter(|c| *c == "wg show intf0").count();
            drop(log);
            match (program, args) {
                // Down at first; up once wireguard-go has had a moment.
                ("wg", ["show", _]) if shows < 3 => Err(Error::Command { command, stderr: "no such device".into() }),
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
        };
        let key = PrivateKey::generate().expect("rng");
        MacOs::with_runner(rec.clone()).apply(&key, &config).await.expect("apply");
        let log = rec.log.lock().expect("lock").clone();
        assert_eq!(
            log,
            [
                "wg show intf0",
                "mkdir -p /var/run/wireguard",
                "env WG_TUN_NAME_FILE=/var/run/wireguard/intf0.name wireguard-go utun",
                "wg show intf0",
                "wg show intf0",
                "wg syncconf intf0 /dev/stdin",
                "cat /var/run/wireguard/intf0.name",
                "ifconfig utun7",
                "ifconfig utun7 inet 10.80.1.3 10.80.1.3 alias",
                "route -q -n add -inet 10.80.1.0/24 -interface utun7",
                "ifconfig utun7 mtu 1420 up",
            ]
        );
        assert!(!log.iter().any(|c| c.contains(&key.to_base64())), "key never on a command line");
    }
}
