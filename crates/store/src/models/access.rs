//! `access_rules` and `firewall_states`: who may reach whom, and what agents applied.

use domain::{
    access::{PortRange, Protocol, Selector, SelectorKind},
    ids::{AccessRuleId, AccessRuleUuid, MachineId, PoolId, UserId},
    store::StoreError,
    time::Timestamp,
    types::Label,
};
use laravel::{db::Json, model::model};

/// One access rule. Each selector is three columns: its kind, and the machine or the label
/// the kind needs (the table checks they fit).
#[model(table = "access_rules")]
pub(crate) struct AccessRule {
    pub id: i64,
    pub uuid: AccessRuleUuid,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub name: String,
    pub from_kind: SelectorKind,
    #[serde(skip)]
    pub from_machine_id: Option<MachineId>,
    pub from_label: Option<String>,
    pub to_kind: SelectorKind,
    #[serde(skip)]
    pub to_machine_id: Option<MachineId>,
    pub to_label: Option<String>,
    pub protocol: Protocol,
    pub ports: Json<Vec<PortRange>>,
    pub enabled: bool,
    #[serde(skip)]
    pub created_by: UserId,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl TryFrom<AccessRule> for domain::access::AccessRule {
    type Error = StoreError;

    fn try_from(r: AccessRule) -> Result<Self, StoreError> {
        let corrupt = || StoreError::Corrupt(format!("access rule {}: selector columns don't fit", r.id));
        let label = |l: &Option<String>| {
            l.as_deref()
                .map(str::parse::<Label>)
                .transpose()
                .map_err(|e| StoreError::Corrupt(format!("access rule {}: {e}", r.id)))
        };
        let from = Selector::from_columns(r.from_kind, r.from_machine_id, label(&r.from_label)?).ok_or_else(corrupt)?;
        let to = Selector::from_columns(r.to_kind, r.to_machine_id, label(&r.to_label)?).ok_or_else(corrupt)?;
        Ok(Self {
            id: AccessRuleId(r.id),
            uuid: r.uuid,
            pool_id: r.pool_id,
            name: r.name,
            from,
            to,
            protocol: r.protocol,
            ports: r.ports.0,
            enabled: r.enabled,
            created_by: r.created_by,
            created_at: Timestamp::from(r.created_at),
            updated_at: Timestamp::from(r.updated_at),
        })
    }
}

/// What a machine's agent last said about its firewall; one row per machine.
#[model(table = "firewall_states")]
pub(crate) struct FirewallState {
    #[key]
    pub machine_id: i64,
    pub rules_version: i64,
    #[serde(skip)]
    pub applied_at: Option<Timestamp>,
    pub error: Option<String>,
    pub dropped_packets: i64,
    pub updated_at: laravel::time::Timestamp,
}

impl From<FirewallState> for domain::access::FirewallState {
    fn from(f: FirewallState) -> Self {
        Self {
            machine_id: MachineId(f.machine_id),
            rules_version: f.rules_version,
            applied_at: f.applied_at,
            error: f.error,
            dropped_packets: f.dropped_packets,
            updated_at: Timestamp::from(f.updated_at),
        }
    }
}
