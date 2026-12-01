//! WireGuard in the Linux kernel, driven with `ip` and `wg` (needs root or CAP_NET_ADMIN).
//!
//! `wg syncconf` takes the whole desired config, so applying is idempotent and peers
//! that are gone are dropped. The private key goes in on stdin, never on a command line.

use std::{fmt::Write as _, future::Future, process::Stdio};

use tokio::io::AsyncWriteExt;

use crate::{Error, PrivateKey, WireGuard};

/// The interface intf owns.
pub const INTERFACE: &str = "intf0";

/// Below a 1500 Ethernet MTU with room for WireGuard over IPv6.
const MTU: &str = "1420";

/// Runs a command. The seam that lets tests check the commands without root.
pub trait Run: Send + Sync {
    /// Run `program args…` with `stdin`; stdout on success.
    fn run(
        &self,
        program: &str,
        args: &[&str],
        stdin: Option<&str>,
    ) -> impl Future<Output = Result<String, Error>> + Send;
}

/// Runs commands for real.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Run for System {
    async fn run(&self, program: &str, args: &[&str], stdin: Option<&str>) -> Result<String, Error> {
        let command = format!("{program} {}", args.join(" "));
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| Error::Spawn { command: command.clone(), source })?;
        if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(input.as_bytes())
                .await
                .map_err(|source| Error::Spawn { command: command.clone(), source })?;
        }
        let out = child.wait_with_output().await.map_err(|source| Error::Spawn { command: command.clone(), source })?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(Error::Command { command, stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned() })
        }
    }
}

/// The kernel backend.
#[derive(Debug, Clone, Default)]
pub struct Linux<R = System> {
    run: R,
}

impl Linux {
    /// Running real commands.
    pub fn new() -> Self {
        Self { run: System }
    }
}

impl<R: Run> Linux<R> {
    /// With another runner (tests).
    pub fn with_runner(run: R) -> Self {
        Self { run }
    }
}

/// The `wg syncconf` input: `[Interface]` and one `[Peer]` per peer.
pub(crate) fn wg_config(key: &PrivateKey, config: &proto::Config) -> String {
    let mut out = format!("[Interface]\nPrivateKey = {}\n", key.to_base64());
    // 0 means any port: leave it out, so `syncconf` keeps the port the interface already has.
    // `ListenPort = 0` would pick a new one on every apply, and the hub would keep sending to
    // the old one until the next keepalive.
    if config.listen_port != 0 {
        let _ = writeln!(out, "ListenPort = {}", config.listen_port);
    }
    for p in &config.peers {
        // Writing to a String cannot fail.
        let _ = write!(out, "\n[Peer]\nPublicKey = {}\n", p.public_key);
        let allowed: Vec<String> = p.allowed_ips.iter().map(ToString::to_string).collect();
        let _ = writeln!(out, "AllowedIPs = {}", allowed.join(", "));
        if let Some(endpoint) = p.endpoint {
            let _ = writeln!(out, "Endpoint = {endpoint}");
        }
        if let Some(keepalive) = p.keepalive {
            let _ = writeln!(out, "PersistentKeepalive = {keepalive}");
        }
    }
    out
}

impl<R: Run> WireGuard for Linux<R> {
    async fn apply(&self, key: &PrivateKey, config: &proto::Config) -> Result<(), Error> {
        if self.run.run("ip", &["link", "show", INTERFACE], None).await.is_err() {
            self.run.run("ip", &["link", "add", INTERFACE, "type", "wireguard"], None).await?;
        }
        self.run.run("wg", &["syncconf", INTERFACE, "/dev/stdin"], Some(&wg_config(key, config))).await?;

        // One address: replace it only when it changed, so the link doesn't blip.
        let address = config.address.to_string();
        let current = self.run.run("ip", &["-o", "-4", "address", "show", "dev", INTERFACE], None).await?;
        if !current.split_whitespace().any(|w| w == address) {
            self.run.run("ip", &["address", "flush", "dev", INTERFACE], None).await?;
            self.run.run("ip", &["address", "add", &address, "dev", INTERFACE], None).await?;
        }
        self.run.run("ip", &["link", "set", INTERFACE, "mtu", MTU, "up"], None).await?;
        if config.forward {
            // The hub passes traffic between machines.
            self.run.run("sysctl", &["-w", "net.ipv4.ip_forward=1"], None).await?;
        }
        Ok(())
    }

    async fn status(&self) -> Result<Vec<proto::PeerStatus>, Error> {
        let dump = self.run.run("wg", &["show", INTERFACE, "dump"], None).await?;
        parse_dump(&dump)
    }

    async fn down(&self) -> Result<(), Error> {
        self.run.run("ip", &["link", "del", INTERFACE], None).await.map(drop)
    }
}

/// `wg show <if> dump`: one interface line, then per peer: public key, preshared key,
/// endpoint, allowed IPs, latest handshake (unix, 0 = never), rx, tx, keepalive.
pub(crate) fn parse_dump(dump: &str) -> Result<Vec<proto::PeerStatus>, Error> {
    dump.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            let [public_key, _, endpoint, _, handshake, rx, tx, ..] = f[..] else {
                return Err(Error::Parse(line.to_owned()));
            };
            let num = |s: &str| s.parse::<u64>().map_err(|_| Error::Parse(line.to_owned()));
            let handshake = num(handshake)?;
            Ok(proto::PeerStatus {
                public_key: public_key.to_owned(),
                endpoint: endpoint.parse().ok(),
                last_handshake: (handshake > 0).then(|| i64::try_from(handshake).unwrap_or(i64::MAX)),
                rx_bytes: num(rx)?,
                tx_bytes: num(tx)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Each command run, with what went to its stdin.
    type Log = Arc<Mutex<Vec<(String, Option<String>)>>>;

    /// Records commands; `ip link show` and `ip address show` answer as told.
    #[derive(Clone, Default)]
    struct Record {
        log: Log,
        link_exists: bool,
        address: String,
    }

    impl Run for Record {
        async fn run(&self, program: &str, args: &[&str], stdin: Option<&str>) -> Result<String, Error> {
            let command = format!("{program} {}", args.join(" "));
            self.log.lock().expect("lock").push((command.clone(), stdin.map(str::to_owned)));
            match (program, args) {
                ("ip", ["link", "show", ..]) if !self.link_exists => {
                    Err(Error::Command { command, stderr: "does not exist".into() })
                }
                ("ip", ["-o", "-4", "address", "show", ..]) => Ok(self.address.clone()),
                _ => Ok(String::new()),
            }
        }
    }

    fn config(forward: bool) -> proto::Config {
        proto::Config {
            address: "10.80.1.3/24".parse().expect("net"),
            listen_port: 51820,
            forward,
            peers: vec![proto::Peer {
                public_key: "hSDwCYkwp1R0i33ctD73Wg2/Og0mOBr066SpjqqbTmo=".into(),
                endpoint: Some("203.0.113.10:51820".parse().expect("endpoint")),
                allowed_ips: vec!["10.80.1.0/24".parse().expect("net")],
                keepalive: Some(25),
            }],
            firewall: None,
        }
    }

    #[tokio::test]
    async fn first_apply_creates_the_interface_and_sets_everything() {
        let rec = Record::default();
        let key = PrivateKey::generate().expect("rng");
        Linux::with_runner(rec.clone()).apply(&key, &config(true)).await.expect("apply");
        let log = rec.log.lock().expect("lock").clone();
        let commands: Vec<&str> = log.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(
            commands,
            [
                "ip link show intf0",
                "ip link add intf0 type wireguard",
                "wg syncconf intf0 /dev/stdin",
                "ip -o -4 address show dev intf0",
                "ip address flush dev intf0",
                "ip address add 10.80.1.3/24 dev intf0",
                "ip link set intf0 mtu 1420 up",
                "sysctl -w net.ipv4.ip_forward=1",
            ]
        );
        let conf = log[2].1.clone().expect("config on stdin");
        assert!(conf.contains(&format!("PrivateKey = {}", key.to_base64())));
        assert!(conf.contains("AllowedIPs = 10.80.1.0/24") && conf.contains("PersistentKeepalive = 25"), "{conf}");
        assert!(!commands.iter().any(|c| c.contains(&key.to_base64())), "key never on a command line");
        assert!(conf.contains("ListenPort = 51820"), "{conf}");
    }

    #[test]
    fn any_port_keeps_the_current_one() {
        let key = PrivateKey::generate().expect("rng");
        let conf = wg_config(&key, &proto::Config { listen_port: 0, ..config(false) });
        assert!(!conf.contains("ListenPort"), "no ListenPort: syncconf keeps the port it has\n{conf}");
    }

    #[tokio::test]
    async fn reapplying_keeps_the_address_and_spokes_dont_forward() {
        let rec = Record {
            link_exists: true,
            address: "5: intf0    inet 10.80.1.3/24 scope global intf0".into(),
            ..Record::default()
        };
        let key = PrivateKey::generate().expect("rng");
        Linux::with_runner(rec.clone()).apply(&key, &config(false)).await.expect("apply");
        let commands: Vec<String> = rec.log.lock().expect("lock").iter().map(|(c, _)| c.clone()).collect();
        assert!(
            !commands.iter().any(|c| c.contains("link add") || c.contains("flush") || c.contains("sysctl")),
            "{commands:?}"
        );
    }

    #[test]
    fn dump_parses() {
        let dump = "privkey\tpubkey\t51820\toff\n\
                    PEERA=\t(none)\t203.0.113.10:51820\t10.80.1.0/24\t1700000000\t1024\t2048\t25\n\
                    PEERB=\t(none)\t(none)\t10.80.1.4/32\t0\t0\t0\toff\n";
        let peers = parse_dump(dump).expect("parse");
        assert_eq!(peers.len(), 2);
        assert_eq!(peers[0].last_handshake, Some(1_700_000_000));
        assert_eq!((peers[0].rx_bytes, peers[0].tx_bytes), (1024, 2048));
        assert_eq!(peers[1].endpoint, None);
        assert_eq!(peers[1].last_handshake, None, "0 means never");
        assert!(parse_dump("if\nbroken line").is_err());
    }
}
