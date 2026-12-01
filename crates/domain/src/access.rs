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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, sqlx::Type, Serialize, Deserialize, ts_rs::TS)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, sqlx::Type, Serialize, Deserialize, ts_rs::TS)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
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
    pub updated_at: Timestamp,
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
}
