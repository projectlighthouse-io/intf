//! Access rules: who may reach whom over a pool's mesh. A pool either lets everything
//! through ([`AccessMode::AllowAll`]) or only what a rule allows ([`AccessMode::DefaultDeny`]).
//! Rules allow only and have no order: traffic is allowed when any enabled rule matches.

use serde::{Deserialize, Serialize};

use crate::{
    ids::{AccessRuleId, AccessRuleUuid, MachineId, PoolId, UserId},
    time::Timestamp,
    types::{Label, ParseError},
};

/// What a pool does with traffic no rule mentions.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS,
)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "access.ts")]
pub enum AccessMode {
    /// Every machine reaches every other (the phase 1 behaviour).
    #[default]
    AllowAll,
    /// Only traffic a rule allows crosses the mesh.
    DefaultDeny,
}

/// What a rule allows.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    sqlx::Type,
    laravel::Enum,
    Serialize,
    Deserialize,
    ts_rs::TS,
)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "access.ts")]
pub enum Protocol {
    /// TCP, on the rule's ports.
    Tcp,
    /// UDP, on the rule's ports.
    Udp,
    /// ICMP (ping). Has no ports.
    Icmp,
    /// Every protocol and port.
    Any,
}

impl Protocol {
    /// Whether the rule's ports mean anything for it.
    pub fn has_ports(self) -> bool {
        matches!(self, Self::Tcp | Self::Udp)
    }
}

/// Ports `from..=to`, with `1 <= from <= to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ts_rs::TS)]
#[serde(try_from = "RawRange")]
#[ts(export, export_to = "access.ts")]
pub struct PortRange {
    /// First port.
    pub from: u16,
    /// Last port, included.
    pub to: u16,
}

#[derive(Deserialize)]
struct RawRange {
    from: u16,
    to: u16,
}

impl TryFrom<RawRange> for PortRange {
    type Error = ParseError;

    fn try_from(r: RawRange) -> Result<Self, ParseError> {
        Self::new(r.from, r.to)
    }
}

impl PortRange {
    /// A checked range.
    ///
    /// # Errors
    /// Port 0, or `from > to`.
    pub fn new(from: u16, to: u16) -> Result<Self, ParseError> {
        if from == 0 || from > to {
            return Err(ParseError::PortRange);
        }
        Ok(Self { from, to })
    }

    /// Whether `port` is in it.
    pub fn contains(self, port: u16) -> bool {
        (self.from..=self.to).contains(&port)
    }
}

impl std::str::FromStr for PortRange {
    type Err = ParseError;

    /// `22` or `8000-8100`.
    fn from_str(s: &str) -> Result<Self, ParseError> {
        let port = |p: &str| p.trim().parse::<u16>().map_err(|_| ParseError::PortRange);
        match s.split_once('-') {
            Some((a, b)) => Self::new(port(a)?, port(b)?),
            None => port(s).and_then(|p| Self::new(p, p)),
        }
    }
}

/// Which machines one end of a rule means.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Selector {
    /// Every machine in the pool.
    Any,
    /// One machine of the same pool.
    Machine(MachineId),
    /// Every machine with this label.
    Label(Label),
}

impl Selector {
    /// Whether a machine with this id and labels is selected.
    pub fn matches(&self, id: MachineId, labels: &[Label]) -> bool {
        match self {
            Self::Any => true,
            Self::Machine(m) => *m == id,
            Self::Label(l) => labels.contains(l),
        }
    }
}

/// How a selector is stored: its kind, plus the machine or label it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize, Deserialize, laravel::Enum)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum SelectorKind {
    /// [`Selector::Any`].
    AnyMachine,
    /// [`Selector::Machine`].
    Machine,
    /// [`Selector::Label`].
    Label,
}

impl Selector {
    /// The stored columns: kind, machine, label.
    pub fn columns(&self) -> (SelectorKind, Option<MachineId>, Option<Label>) {
        match self {
            Self::Any => (SelectorKind::AnyMachine, None, None),
            Self::Machine(m) => (SelectorKind::Machine, Some(*m), None),
            Self::Label(l) => (SelectorKind::Label, None, Some(l.clone())),
        }
    }

    /// Back from the stored columns. `None` when they don't fit together (the table's
    /// checks prevent that).
    pub fn from_columns(kind: SelectorKind, machine: Option<MachineId>, label: Option<Label>) -> Option<Self> {
        match (kind, machine, label) {
            (SelectorKind::AnyMachine, None, None) => Some(Self::Any),
            (SelectorKind::Machine, Some(m), None) => Some(Self::Machine(m)),
            (SelectorKind::Label, None, Some(l)) => Some(Self::Label(l)),
            _ => None,
        }
    }
}

/// One rule: `from` may reach `to` over `protocol` on `ports`.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessRule {
    /// Internal id.
    pub id: AccessRuleId,
    /// Public id.
    pub uuid: AccessRuleUuid,
    /// Its pool.
    pub pool_id: PoolId,
    /// e.g. "ssh from mac".
    pub name: String,
    /// Who starts the connection.
    pub from: Selector,
    /// Who accepts it.
    pub to: Selector,
    /// What is allowed.
    pub protocol: Protocol,
    /// Destination ports; empty = all. Always empty unless the protocol has ports.
    pub ports: Vec<PortRange>,
    /// Off rules allow nothing.
    pub enabled: bool,
    /// Who made it.
    pub created_by: UserId,
    /// Made.
    pub created_at: Timestamp,
    /// Last changed.
    pub updated_at: Timestamp,
}

/// A rule's editable part: what a new rule needs, and what an edit replaces.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSpec {
    /// e.g. "ssh from mac".
    pub name: String,
    /// Who starts the connection.
    pub from: Selector,
    /// Who accepts it.
    pub to: Selector,
    /// What is allowed.
    pub protocol: Protocol,
    /// Destination ports; empty = all. Dropped unless the protocol has ports.
    pub ports: Vec<PortRange>,
    /// Off rules allow nothing.
    pub enabled: bool,
}

impl RuleSpec {
    /// The ports as stored: none unless the protocol has ports, sorted, no duplicates.
    pub fn stored_ports(&self) -> Vec<PortRange> {
        if !self.protocol.has_ports() {
            return Vec::new();
        }
        let mut ports = self.ports.clone();
        ports.sort_unstable();
        ports.dedup();
        ports
    }
}

/// What a machine's agent last said about its firewall.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FirewallState {
    /// The machine.
    pub machine_id: MachineId,
    /// The policy version it last applied.
    pub rules_version: i64,
    /// When it applied it.
    pub applied_at: Option<Timestamp>,
    /// Why it couldn't, when it failed closed.
    pub error: Option<String>,
    /// Packets dropped for no rule since the agent started.
    pub dropped_packets: i64,
    /// Last report.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub updated_at: Timestamp,
}

/// A machine as the rules see it.
#[derive(Debug, Clone, Copy)]
pub struct Member<'a> {
    /// The machine.
    pub id: MachineId,
    /// Its labels.
    pub labels: &'a [Label],
}

/// Traffic one machine accepts from another.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Inbound {
    /// Who may start it.
    pub from: MachineId,
    /// Over what.
    pub protocol: Protocol,
    /// On which of the receiver's ports; empty = all.
    pub ports: Vec<PortRange>,
}

/// What `target` accepts over the mesh. `None`: everything (allow-all pools). Otherwise
/// only these, sorted; replies to its own connections are always let back in.
pub fn inbound(
    mode: AccessMode,
    rules: &[AccessRule],
    members: &[Member<'_>],
    target: MachineId,
) -> Option<Vec<Inbound>> {
    if mode == AccessMode::AllowAll {
        return None;
    }
    let Some(me) = members.iter().find(|m| m.id == target) else { return Some(Vec::new()) };
    let mut allowed: Vec<Inbound> = rules
        .iter()
        .filter(|r| r.enabled && r.to.matches(me.id, me.labels))
        .flat_map(|r| {
            members.iter().filter(move |m| m.id != target && r.from.matches(m.id, m.labels)).map(move |m| Inbound {
                from: m.id,
                protocol: r.protocol,
                ports: if r.protocol.has_ports() { r.ports.clone() } else { Vec::new() },
            })
        })
        .collect();
    allowed.sort();
    allowed.dedup();
    Some(allowed)
}

/// Why traffic is or isn't allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The pool allows everything.
    AllowAll,
    /// These rules allow it.
    Rules(Vec<AccessRuleUuid>),
    /// No rule allows it.
    Denied,
}

impl Verdict {
    /// Whether the traffic gets through.
    pub fn allowed(&self) -> bool {
        !matches!(self, Self::Denied)
    }
}

/// Can `from` reach `to` over `protocol` on `port` (ignored for ICMP; `None` = any port)?
pub fn check(
    mode: AccessMode,
    rules: &[AccessRule],
    members: &[Member<'_>],
    from: MachineId,
    to: MachineId,
    protocol: Protocol,
    port: Option<u16>,
) -> Verdict {
    if mode == AccessMode::AllowAll {
        return Verdict::AllowAll;
    }
    let find = |id| members.iter().find(|m| m.id == id);
    let (Some(src), Some(dst)) = (find(from), find(to)) else { return Verdict::Denied };
    let by: Vec<AccessRuleUuid> = rules
        .iter()
        .filter(|r| r.enabled && r.from.matches(src.id, src.labels) && r.to.matches(dst.id, dst.labels))
        .filter(|r| r.protocol == Protocol::Any || r.protocol == protocol)
        .filter(|r| {
            !r.protocol.has_ports() || r.ports.is_empty() || port.is_some_and(|p| r.ports.iter().any(|x| x.contains(p)))
        })
        .map(|r| r.uuid)
        .collect();
    if by.is_empty() { Verdict::Denied } else { Verdict::Rules(by) }
}

/// Whether any traffic at all may flow between `a` and `b`, in either direction: what the
/// network map shows as a usable link.
pub fn linked(mode: AccessMode, rules: &[AccessRule], members: &[Member<'_>], a: MachineId, b: MachineId) -> bool {
    let reaches = |x: MachineId, y: MachineId| {
        inbound(mode, rules, members, y).is_none_or(|allowed| allowed.iter().any(|i| i.from == x))
    };
    reaches(a, b) || reaches(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_ranges_parse_and_check() {
        assert_eq!("22".parse(), Ok(PortRange { from: 22, to: 22 }));
        assert_eq!(" 8000 - 8100".parse(), Ok(PortRange { from: 8000, to: 8100 }));
        assert!("0".parse::<PortRange>().is_err());
        assert!("90-80".parse::<PortRange>().is_err());
        assert!("ssh".parse::<PortRange>().is_err());
        assert!(serde_json::from_str::<PortRange>(r#"{"from":9,"to":8}"#).is_err());
        assert!(PortRange::new(80, 90).expect("range").contains(90));
    }

    #[test]
    fn ports_are_kept_only_for_tcp_and_udp() {
        let p = |s: &str| s.parse::<PortRange>().expect("range");
        let mut spec = RuleSpec {
            name: "x".into(),
            from: Selector::Any,
            to: Selector::Any,
            protocol: Protocol::Tcp,
            ports: vec![p("443"), p("22"), p("22")],
            enabled: true,
        };
        assert_eq!(spec.stored_ports(), vec![p("22"), p("443")]);
        spec.protocol = Protocol::Icmp;
        assert!(spec.stored_ports().is_empty());
    }

    #[test]
    fn selector_columns_round_trip() {
        let label: Label = "db".parse().expect("label");
        for s in [Selector::Any, Selector::Machine(MachineId(3)), Selector::Label(label)] {
            let (k, m, l) = s.columns();
            assert_eq!(Selector::from_columns(k, m, l), Some(s));
        }
        assert_eq!(Selector::from_columns(SelectorKind::Machine, None, None), None);
    }

    fn rule(n: u8, from: Selector, to: Selector, protocol: Protocol, ports: &[&str]) -> AccessRule {
        AccessRule {
            id: AccessRuleId(i64::from(n)),
            uuid: AccessRuleUuid::new(),
            pool_id: PoolId(1),
            name: format!("rule {n}"),
            from,
            to,
            protocol,
            ports: ports.iter().map(|p| p.parse().expect("range")).collect(),
            enabled: true,
            created_by: UserId(1),
            created_at: Timestamp(0),
            updated_at: Timestamp(0),
        }
    }

    #[test]
    fn policy_inbound_check_and_links() {
        let (mac, vm, db) = (MachineId(1), MachineId(2), MachineId(3));
        let db_label: Label = "db".parse().expect("label");
        let labels = [db_label.clone()];
        let members =
            [Member { id: mac, labels: &[] }, Member { id: vm, labels: &[] }, Member { id: db, labels: &labels }];
        let ssh = rule(1, Selector::Machine(mac), Selector::Machine(db), Protocol::Tcp, &["22"]);
        let pg = rule(2, Selector::Machine(vm), Selector::Label(db_label), Protocol::Tcp, &["5432"]);
        let mut off = rule(3, Selector::Any, Selector::Any, Protocol::Any, &[]);
        off.enabled = false;
        let rules = [ssh.clone(), pg.clone(), off];
        let deny = AccessMode::DefaultDeny;

        assert_eq!(inbound(AccessMode::AllowAll, &rules, &members, db), None, "allow-all: no firewall");
        let into_db = inbound(deny, &rules, &members, db).expect("rules");
        assert_eq!(into_db.iter().map(|i| (i.from, i.ports[0].from)).collect::<Vec<_>>(), [(mac, 22), (vm, 5432)]);
        assert_eq!(inbound(deny, &rules, &members, mac), Some(Vec::new()), "nothing may reach the mac");

        assert_eq!(check(deny, &rules, &members, mac, db, Protocol::Tcp, Some(22)), Verdict::Rules(vec![ssh.uuid]));
        assert_eq!(check(deny, &rules, &members, mac, db, Protocol::Tcp, Some(5432)), Verdict::Denied);
        assert_eq!(check(deny, &rules, &members, vm, db, Protocol::Tcp, Some(5432)), Verdict::Rules(vec![pg.uuid]));
        assert_eq!(check(deny, &rules, &members, db, mac, Protocol::Tcp, Some(22)), Verdict::Denied, "one way only");
        assert_eq!(check(deny, &rules, &members, mac, db, Protocol::Icmp, None), Verdict::Denied, "disabled rule");
        assert!(check(AccessMode::AllowAll, &rules, &members, db, mac, Protocol::Udp, None).allowed());

        assert!(linked(deny, &rules, &members, db, mac), "either direction counts");
        assert!(!linked(deny, &rules, &members, mac, vm));
        assert!(linked(AccessMode::AllowAll, &rules, &members, mac, vm));
    }

    #[test]
    fn any_protocol_and_empty_ports_allow_every_port() {
        let (a, b) = (MachineId(1), MachineId(2));
        let members = [Member { id: a, labels: &[] }, Member { id: b, labels: &[] }];
        let rules = [rule(1, Selector::Any, Selector::Machine(b), Protocol::Any, &[])];
        let deny = AccessMode::DefaultDeny;
        assert!(check(deny, &rules, &members, a, b, Protocol::Udp, Some(53)).allowed());
        assert!(check(deny, &rules, &members, a, b, Protocol::Icmp, None).allowed());
        let tcp = [rule(2, Selector::Any, Selector::Any, Protocol::Tcp, &[])];
        assert!(check(deny, &tcp, &members, a, b, Protocol::Tcp, None).allowed(), "no ports = all ports");
        assert!(!check(deny, &tcp, &members, a, b, Protocol::Udp, Some(53)).allowed());
    }
}
