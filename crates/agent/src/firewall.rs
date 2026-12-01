//! The firewall on the mesh interface: only what the pool's access rules allow gets in.
//! Picked by the same config name as WireGuard: `linux` uses nftables, `macos` uses a pf
//! anchor, `fake` keeps the rules in memory. intf only ever touches its own table
//! (`inet intf`) or anchor (`com.apple/intf`), never the rest of the machine's firewall.
//!
//! Each apply replaces the whole rule set in one step (`nft -f` is one transaction,
//! `pfctl -f` loads an anchor whole), so there is never a half-applied state.

use std::{
    fmt::Write as _,
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
};

use proto::{Allow, FirewallStatus, Protocol};
use wg::{
    DriverName,
    linux::{Run, System},
};

/// The nftables table intf owns.
const TABLE: &str = "intf";

/// The pf anchor intf owns. Under `com.apple/`, which macOS's stock `/etc/pf.conf` already
/// evaluates, so nothing outside intf's anchor is edited.
const ANCHOR: &str = "com.apple/intf";

/// Where `wireguard-go` writes the Mac's utun name.
const UTUN_NAME_FILE: &str = "/var/run/wireguard/intf0.name";

/// The firewall backend.
#[derive(Clone)]
enum Backend {
    Nft,
    Pf,
    Fake(Arc<Mutex<FakeState>>),
}

/// What the fake firewall holds: for tests.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FakeState {
    /// The rules in force, if any.
    pub rules: Option<proto::Firewall>,
    /// Fail the next apply with this message.
    pub fail_with: Option<String>,
    /// What `dropped` reports.
    pub dropped: u64,
}

/// The machine's mesh firewall and what was last done with it. Cheap to clone.
#[derive(Clone)]
pub struct Firewall {
    backend: Backend,
    status: Arc<Mutex<FirewallStatus>>,
}

impl Firewall {
    /// The firewall `driver` names.
    pub fn new(driver: DriverName) -> Self {
        let backend = match driver {
            DriverName::Linux => Backend::Nft,
            DriverName::MacOs => Backend::Pf,
            DriverName::Fake => Backend::Fake(Arc::default()),
        };
        Self { backend, status: Arc::default() }
    }

    /// The fake's state, for tests. `None` for real backends.
    pub fn fake(&self) -> Option<Arc<Mutex<FakeState>>> {
        match &self.backend {
            Backend::Fake(state) => Some(state.clone()),
            _ => None,
        }
    }

    /// Put `rules` in force (`None`: remove intf's rules, everything gets in). On failure
    /// the error is kept for the next heartbeat and returned, and the caller takes the
    /// mesh down: a machine that can't enforce its rules fails closed.
    pub async fn apply(&self, rules: Option<&proto::Firewall>) -> Result<(), String> {
        let result = match &self.backend {
            Backend::Nft => nft_apply(&System, rules).await,
            Backend::Pf => pf_apply(&System, rules).await,
            Backend::Fake(state) => {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                match state.fail_with.take() {
                    Some(e) => Err(e),
                    None => {
                        state.rules = rules.cloned();
                        Ok(())
                    }
                }
            }
        };
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        match &result {
            Ok(()) => {
                status.applied = rules.map(|r| r.version);
                status.error = None;
            }
            Err(e) => {
                status.applied = None;
                status.error = Some(e.clone());
            }
        }
        result
    }

    /// The last apply's outcome and the packets dropped so far.
    pub async fn status(&self) -> FirewallStatus {
        let dropped = match &self.backend {
            Backend::Nft => nft_dropped(&System).await,
            Backend::Pf => pf_dropped(&System).await,
            Backend::Fake(state) => Some(state.lock().unwrap_or_else(PoisonError::into_inner).dropped),
        };
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner).clone();
        status.dropped = if status.applied.is_some() { dropped.unwrap_or(0) } else { 0 };
        status
    }
}

/// `ip saddr 10.80.1.2` or `ip6 saddr …`.
fn nft_from(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(_) => format!("ip saddr {ip}"),
        IpAddr::V6(_) => format!("ip6 saddr {ip}"),
    }
}

/// `{ 22, 8000-8100 }`.
fn nft_ports(ports: &[(u16, u16)]) -> String {
    let list: Vec<String> =
        ports.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    format!("{{ {} }}", list.join(", "))
}

fn nft_allow(a: &Allow) -> String {
    let from = nft_from(a.from);
    match (a.protocol, a.ports.is_empty()) {
        (Protocol::Any, _) => format!("{from} accept"),
        (Protocol::Icmp, _) => format!("{from} meta l4proto {{ icmp, ipv6-icmp }} accept"),
        (Protocol::Tcp, true) => format!("{from} meta l4proto tcp accept"),
        (Protocol::Udp, true) => format!("{from} meta l4proto udp accept"),
        (Protocol::Tcp, false) => format!("{from} tcp dport {} accept", nft_ports(&a.ports)),
        (Protocol::Udp, false) => format!("{from} udp dport {} accept", nft_ports(&a.ports)),
    }
}

/// The whole `nft -f` script. Creating the table first makes the delete safe when it
/// doesn't exist yet; both run in one transaction.
pub fn nft_script(rules: Option<&proto::Firewall>) -> String {
    let mut s = format!("table inet {TABLE} {{}}\ndelete table inet {TABLE}\n");
    let Some(rules) = rules else { return s };
    let iface = wg::linux::INTERFACE;
    let _ = write!(
        s,
        "table inet {TABLE} {{\n\
         \tcounter dropped {{}}\n\
         \tchain input {{\n\
         \t\ttype filter hook input priority filter; policy accept;\n\
         \t\tiifname != \"{iface}\" accept\n\
         \t\tct state established,related accept\n"
    );
    for a in &rules.allow {
        let _ = writeln!(s, "\t\tiifname \"{iface}\" {}", nft_allow(a));
    }
    let _ = write!(s, "\t\tcounter name dropped drop\n\t}}\n}}\n");
    s
}

async fn nft_apply(run: &impl Run, rules: Option<&proto::Firewall>) -> Result<(), String> {
    run.run("nft", &["-f", "-"], Some(&nft_script(rules))).await.map(drop).map_err(|e| e.to_string())
}

/// `packets 12 bytes 840` in `nft list counter`.
fn packets_after(out: &str, word: &str) -> Option<u64> {
    let mut words = out.split_whitespace();
    words.find(|w| w.trim_end_matches(':') == word)?;
    words.next()?.trim_end_matches(',').parse().ok()
}

async fn nft_dropped(run: &impl Run) -> Option<u64> {
    let out = run.run("nft", &["list", "counter", "inet", TABLE, "dropped"], None).await.ok()?;
    packets_after(&out, "packets")
}

fn pf_ports(ports: &[(u16, u16)]) -> String {
    let list: Vec<String> =
        ports.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect();
    format!("{{ {} }}", list.join(", "))
}

/// The anchor's rules for the mesh interface `utun`. Quick rules: first match wins.
pub fn pf_rules(utun: &str, rules: &proto::Firewall) -> String {
    let mut s = format!("pass out quick on {utun} all keep state\n");
    for a in &rules.allow {
        let family = if a.from.is_ipv4() { "inet" } else { "inet6" };
        let from = a.from;
        let _ = match (a.protocol, a.ports.is_empty()) {
            (Protocol::Any, _) => writeln!(s, "pass in quick on {utun} {family} from {from} to any keep state"),
            (Protocol::Icmp, _) => {
                let icmp = if a.from.is_ipv4() { "icmp" } else { "icmp6" };
                writeln!(s, "pass in quick on {utun} {family} proto {icmp} from {from} to any keep state")
            }
            (p, ports_empty) => {
                let proto = if p == Protocol::Tcp { "tcp" } else { "udp" };
                let port = if ports_empty { String::new() } else { format!(" port {}", pf_ports(&a.ports)) };
                writeln!(s, "pass in quick on {utun} {family} proto {proto} from {from} to any{port} keep state")
            }
        };
    }
    let _ = writeln!(s, "block drop in quick on {utun} all label \"intf-dropped\"");
    s
}

async fn pf_apply(run: &impl Run, rules: Option<&proto::Firewall>) -> Result<(), String> {
    let err = |e: wg::Error| e.to_string();
    let Some(rules) = rules else {
        return run.run("pfctl", &["-a", ANCHOR, "-F", "rules"], None).await.map(drop).map_err(err);
    };
    // intf doesn't switch pf on: that would change the machine's firewall beyond its anchor.
    let info = run.run("pfctl", &["-s", "info"], None).await.map_err(err)?;
    if !info.contains("Status: Enabled") {
        return Err("pf is disabled, so access rules can't be enforced: enable it with `sudo pfctl -E`".into());
    }
    let utun = run.run("cat", &[UTUN_NAME_FILE], None).await.map_err(err)?.trim().to_owned();
    if utun.is_empty() || !utun.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("unexpected mesh interface name `{utun}`"));
    }
    run.run("pfctl", &["-a", ANCHOR, "-f", "-"], Some(&pf_rules(&utun, rules))).await.map(drop).map_err(err)
}

async fn pf_dropped(run: &impl Run) -> Option<u64> {
    let out = run.run("pfctl", &["-a", ANCHOR, "-v", "-s", "rules"], None).await.ok()?;
    // The block rule's stats follow it: `[ Evaluations: 9  Packets: 4  Bytes: 240 ... ]`.
    let block = out.find("intf-dropped")?;
    packets_after(&out[block..], "Packets")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> proto::Firewall {
        let mac: IpAddr = "10.80.1.2".parse().expect("ip");
        let vm: IpAddr = "10.80.1.3".parse().expect("ip");
        proto::Firewall {
            version: 7,
            allow: vec![
                Allow { from: mac, protocol: Protocol::Tcp, ports: vec![(22, 22), (8000, 8100)] },
                Allow { from: vm, protocol: Protocol::Icmp, ports: vec![] },
                Allow { from: vm, protocol: Protocol::Udp, ports: vec![] },
            ],
        }
    }

    #[test]
    fn nft_script_allows_listed_traffic_and_counts_the_rest() {
        let s = nft_script(Some(&rules()));
        assert!(s.starts_with("table inet intf {}\ndelete table inet intf\n"), "replaces the table whole");
        assert!(s.contains("iifname != \"intf0\" accept"), "other interfaces untouched");
        assert!(s.contains("ct state established,related accept"), "replies get back in");
        assert!(s.contains("iifname \"intf0\" ip saddr 10.80.1.2 tcp dport { 22, 8000-8100 } accept"));
        assert!(s.contains("iifname \"intf0\" ip saddr 10.80.1.3 meta l4proto { icmp, ipv6-icmp } accept"));
        assert!(s.contains("iifname \"intf0\" ip saddr 10.80.1.3 meta l4proto udp accept"));
        assert!(s.trim_end().ends_with("counter name dropped drop\n\t}\n}"));
        assert_eq!(nft_script(None), "table inet intf {}\ndelete table inet intf\n", "allow-all removes it");
    }

    #[test]
    fn pf_rules_pass_listed_traffic_then_block() {
        let s = pf_rules("utun5", &rules());
        assert!(
            s.contains("pass in quick on utun5 inet proto tcp from 10.80.1.2 to any port { 22, 8000:8100 } keep state")
        );
        assert!(s.contains("pass in quick on utun5 inet proto icmp from 10.80.1.3 to any keep state"));
        assert!(s.contains("pass in quick on utun5 inet proto udp from 10.80.1.3 to any keep state"));
        assert!(s.ends_with("block drop in quick on utun5 all label \"intf-dropped\"\n"));
    }

    #[test]
    fn dropped_counts_parse() {
        let nft = "table inet intf {\n\tcounter dropped {\n\t\tpackets 12 bytes 840\n\t}\n}";
        assert_eq!(packets_after(nft, "packets"), Some(12));
        let pf = "block drop in quick on utun5 all label \"intf-dropped\"\n  [ Evaluations: 9  Packets: 4  Bytes: 240  States: 0 ]";
        assert_eq!(packets_after(&pf[pf.find("intf-dropped").expect("rule")..], "Packets"), Some(4));
    }

    #[tokio::test]
    async fn fake_applies_reports_and_fails() {
        let fw = Firewall::new(DriverName::Fake);
        let fake = fw.fake().expect("fake");
        fw.apply(Some(&rules())).await.expect("apply");
        fake.lock().expect("lock").dropped = 3;
        assert_eq!(fw.status().await, FirewallStatus { applied: Some(7), error: None, dropped: 3 });

        fake.lock().expect("lock").fail_with = Some("nft: not found".into());
        assert!(fw.apply(Some(&rules())).await.is_err());
        let status = fw.status().await;
        assert_eq!((status.applied, status.error.as_deref(), status.dropped), (None, Some("nft: not found"), 0));

        fw.apply(None).await.expect("allow all");
        assert_eq!(fw.status().await, FirewallStatus::default());
    }
}
