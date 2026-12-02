//! Access rules: the pool's Rules page, rule edits, the default-deny switch and the
//! "can A reach B on P?" checker. Every change is pushed to the agents at once and goes in
//! the activity log.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use domain::{
    access::{self, AccessMode, AccessRule, PortRange, Protocol, RuleSpec, Selector, Verdict},
    activity::Activity,
    ids::{AccessRuleUuid, MachineId, MachineUuid},
    machines::MachineWithPresence,
    store::{AccessStore, MachineStore, StoreError},
    time::Timestamp,
    types::Label,
};
use serde::{Deserialize, Serialize};

use super::{invalid, pools::PoolSummary, server_error};
use crate::{
    access::{ManagePool, PoolAccess},
    agents,
    client_ip::ClientIp,
    mesh::{self, Access},
    requests::access::{AccessModeChange, AccessRule as RuleForm},
    state::App,
    users::User,
};

use super::Result;

/// One end of a rule, as the page shows and the form sends it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct SelectorView {
    /// `any`, `machine:<uuid>` or `label:<label>`: what the form sends back.
    value: String,
    /// "Any machine", "mac", "label db".
    label: String,
}

/// A rule in the list.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct RuleView {
    uuid: AccessRuleUuid,
    name: String,
    from: SelectorView,
    to: SelectorView,
    protocol: Protocol,
    /// `22, 8000-8100`; empty = every port.
    ports: String,
    enabled: bool,
}

/// A machine to pick in a selector.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct MachineOption {
    uuid: MachineUuid,
    name: String,
    labels: Vec<Label>,
}

/// Where a machine's firewall stands.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "access.ts")]
pub enum FirewallTone {
    /// No rules to enforce: the pool allows everything.
    AllowAll,
    /// The current rules are in force.
    Applied,
    /// The agent hasn't confirmed the current rules yet (offline, or an older agent).
    Pending,
    /// The agent couldn't apply them and took its mesh down.
    Failed,
}

/// A machine's firewall.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct FirewallView {
    uuid: MachineUuid,
    name: String,
    tone: FirewallTone,
    error: Option<String>,
    /// Packets dropped for no rule since its agent started.
    dropped: i64,
}

/// The checker's answer.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct CheckView {
    allowed: bool,
    /// "mac can reach db on TCP 22".
    text: String,
    /// Names of the rules that allow it.
    rules: Vec<String>,
}

/// Props for `pools/rules`.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "access.ts")]
pub struct RulesPage {
    pool: PoolSummary,
    mode: AccessMode,
    /// Owners and admins change rules; members read them.
    can_manage: bool,
    rules: Vec<RuleView>,
    machines: Vec<MachineOption>,
    /// Every label in use, for selectors.
    labels: Vec<Label>,
    firewalls: Vec<FirewallView>,
    /// In an allow-all pool: the pairs of machines that couldn't reach each other at all
    /// once default-deny is on. Shown before turning it on.
    cut_off: Vec<[String; 2]>,
    /// The checker's answer, when it was asked.
    check: Option<CheckView>,
}

/// `?from=&to=&protocol=&port=`: the checker's question.
#[derive(Deserialize, Default)]
pub struct CheckQuery {
    from: Option<MachineUuid>,
    to: Option<MachineUuid>,
    protocol: Option<Protocol>,
    port: Option<u16>,
}

fn name_of(machines: &[MachineWithPresence], id: MachineId) -> String {
    machines
        .iter()
        .find(|m| m.machine.id == id)
        .map_or_else(|| "a removed machine".into(), |m| m.machine.name.to_string())
}

fn selector_view(s: &Selector, machines: &[MachineWithPresence]) -> SelectorView {
    match s {
        Selector::Any => SelectorView { value: "any".into(), label: "Any machine".into() },
        Selector::Machine(id) => {
            let uuid = machines.iter().find(|m| m.machine.id == *id).map(|m| m.machine.uuid.to_string());
            SelectorView { value: format!("machine:{}", uuid.unwrap_or_default()), label: name_of(machines, *id) }
        }
        Selector::Label(l) => SelectorView { value: format!("label:{l}"), label: format!("label {l}") },
    }
}

fn ports_text(ports: &[PortRange]) -> String {
    ports
        .iter()
        .map(|p| if p.from == p.to { p.from.to_string() } else { format!("{}-{}", p.from, p.to) })
        .collect::<Vec<_>>()
        .join(", ")
}

fn protocol_text(p: Protocol) -> &'static str {
    match p {
        Protocol::Tcp => "TCP",
        Protocol::Udp => "UDP",
        Protocol::Icmp => "ICMP",
        Protocol::Any => "any protocol",
    }
}

/// `GET /pools/{pool}/rules`.
pub async fn index(cx: crate::edge::Intf, access: PoolAccess, Query(q): Query<CheckQuery>) -> Result<inertia::Page> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let rules_access = Access::load(&cx.store, pool.id).await.map_err(server_error)?;
    let members = rules_access.members(&machines);
    let states = cx.store.firewall_states(pool.id).await.map_err(server_error)?;

    let rules = rules_access
        .rules
        .iter()
        .map(|r| RuleView {
            uuid: r.uuid,
            name: r.name.clone(),
            from: selector_view(&r.from, &machines),
            to: selector_view(&r.to, &machines),
            protocol: r.protocol,
            ports: ports_text(&r.ports),
            enabled: r.enabled,
        })
        .collect();
    let mut labels: Vec<Label> = rules_access.labels.values().flatten().cloned().collect();
    labels.sort();
    labels.dedup();
    let options = machines
        .iter()
        .map(|m| MachineOption {
            uuid: m.machine.uuid,
            name: m.machine.name.to_string(),
            labels: rules_access.labels.get(&m.machine.id).cloned().unwrap_or_default(),
        })
        .collect();

    let firewalls = machines
        .iter()
        .map(|m| {
            let state = states.iter().find(|s| s.machine_id == m.machine.id);
            let want = mesh::firewall_for(pool, &m.machine, &machines, &rules_access).map(|f| f.version);
            let tone = match (want, state) {
                (_, Some(s)) if s.error.is_some() => FirewallTone::Failed,
                (None, _) => FirewallTone::AllowAll,
                (Some(v), Some(s)) if u64::try_from(s.rules_version).ok() == Some(v) => FirewallTone::Applied,
                (Some(_), _) => FirewallTone::Pending,
            };
            FirewallView {
                uuid: m.machine.uuid,
                name: m.machine.name.to_string(),
                tone,
                error: state.and_then(|s| s.error.clone()),
                dropped: state.map_or(0, |s| s.dropped_packets),
            }
        })
        .collect();

    let cut_off = if pool.access_mode == AccessMode::AllowAll {
        let mut pairs = Vec::new();
        for (i, a) in machines.iter().enumerate() {
            for b in &machines[i + 1..] {
                let (a, b) = (a.machine.id, b.machine.id);
                if !access::linked(AccessMode::DefaultDeny, &rules_access.rules, &members, a, b) {
                    pairs.push([name_of(&machines, a), name_of(&machines, b)]);
                }
            }
        }
        pairs
    } else {
        Vec::new()
    };

    let check = match (q.from, q.to, q.protocol) {
        (Some(from), Some(to), Some(protocol)) => {
            let id = |uuid: MachineUuid| machines.iter().find(|m| m.machine.uuid == uuid).map(|m| m.machine.id);
            match (id(from), id(to)) {
                (Some(a), Some(b)) => {
                    let port = q.port.filter(|_| protocol == Protocol::Tcp || protocol == Protocol::Udp);
                    let verdict = access::check(pool.access_mode, &rules_access.rules, &members, a, b, protocol, port);
                    let over = match port {
                        Some(p) => format!("{} {p}", protocol_text(protocol)),
                        None => protocol_text(protocol).to_owned(),
                    };
                    let (an, bn) = (name_of(&machines, a), name_of(&machines, b));
                    let names = |uuids: &[AccessRuleUuid]| {
                        rules_access.rules.iter().filter(|r| uuids.contains(&r.uuid)).map(|r| r.name.clone()).collect()
                    };
                    Some(match verdict {
                        Verdict::AllowAll => CheckView {
                            allowed: true,
                            text: format!("{an} can reach {bn}: this pool allows all traffic"),
                            rules: vec![],
                        },
                        Verdict::Rules(by) => CheckView {
                            allowed: true,
                            text: format!("{an} can reach {bn} over {over}"),
                            rules: names(&by),
                        },
                        Verdict::Denied => CheckView {
                            allowed: false,
                            text: format!("{an} can't reach {bn} over {over}: no rule allows it"),
                            rules: vec![],
                        },
                    })
                }
                _ => None,
            }
        }
        _ => None,
    };

    Ok(inertia::render(
        "pools/rules",
        RulesPage {
            pool: super::pools::summary(pool, &machines),
            mode: pool.access_mode,
            can_manage: access.role.manages_pools(),
            rules,
            machines: options,
            labels,
            firewalls,
            cut_off,
            check,
        },
    ))
}

/// The form as a rule: selectors must name this pool's machines, ports must parse.
fn spec(form: &RuleForm, machines: &[MachineWithPresence]) -> Result<RuleSpec> {
    let protocol: Protocol =
        serde_json::from_value(serde_json::Value::String(form.protocol.clone())).map_err(|_| laravel::abort(400))?;
    let selector = |field: &'static str, s: &str| -> Result<Selector> {
        let bad = || invalid(field, "Pick any machine, a machine of this pool, or a label.");
        match s.trim().split_once(':') {
            None if s.trim() == "any" => Ok(Selector::Any),
            Some(("machine", uuid)) => {
                let uuid: MachineUuid = uuid.parse().map_err(|_| bad())?;
                let m = machines.iter().find(|m| m.machine.uuid == uuid).ok_or_else(bad)?;
                Ok(Selector::Machine(m.machine.id))
            }
            Some(("label", label)) => Ok(Selector::Label(label.parse().map_err(|_| bad())?)),
            _ => Err(bad()),
        }
    };
    let ports = if protocol.has_ports() {
        form.ports
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::parse::<PortRange>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| {
                invalid("ports", "Ports are numbers from 1 to 65535, or ranges like 8000-8100, comma separated.")
            })?
    } else {
        Vec::new()
    };
    if ports.len() > 20 {
        return Err(invalid("ports", "At most 20 ports or ranges per rule."));
    }
    Ok(RuleSpec {
        name: form.name.trim().to_owned(),
        from: selector("from", &form.from)?,
        to: selector("to", &form.to)?,
        protocol,
        ports,
        enabled: form.enabled,
    })
}

fn here(pool: &domain::pools::Pool) -> String {
    format!("/pools/{}/rules", pool.uuid)
}

/// `POST /pools/{pool}/rules`. Owners and admins.
pub async fn store(cx: crate::edge::Intf, ip: ClientIp, access: ManagePool, input: Valid<RuleForm>) -> Result<Redirect> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let spec = spec(&input, &machines)?;
    let user = access.user.id;
    let rule = cx
        .store
        .create_access_rule(pool.id, spec, domain::ids::UserId(user), Timestamp::now())
        .await
        .map_err(server_error)?;
    tracing::info!(rule = %rule.uuid, "access rule added");
    crate::activity::pool(&cx, pool, user, Some(ip), Activity::AccessRuleAdded { rule: rule.uuid, name: rule.name })
        .await;
    agents::push_pool(&cx, pool.id).await;
    Ok(super::to(here(pool)))
}

/// `{rule}` in the path.
#[derive(Deserialize)]
pub struct RulePath {
    rule: AccessRuleUuid,
}

async fn find(cx: &App, pool: &domain::pools::Pool, uuid: AccessRuleUuid) -> Result<AccessRule> {
    match cx.store.access_rule(pool.id, uuid).await {
        Ok(r) => Ok(r),
        Err(StoreError::NotFound) => Err(super::not_found()),
        Err(e) => Err(server_error(e)),
    }
}

/// `PATCH /pools/{pool}/rules/{rule}`. Owners and admins.
pub async fn update(
    cx: crate::edge::Intf,
    ip: ClientIp,
    access: ManagePool,
    Params(RulePath { rule }): Params<RulePath>,
    input: Valid<RuleForm>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let rule = find(&cx, pool, rule).await?;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let spec = spec(&input, &machines)?;
    let rule = cx.store.update_access_rule(rule.id, spec, Timestamp::now()).await.map_err(server_error)?;
    tracing::info!(rule = %rule.uuid, "access rule changed");
    let event = Activity::AccessRuleChanged { rule: rule.uuid, name: rule.name };
    crate::activity::pool(&cx, pool, access.user.id, Some(ip), event).await;
    agents::push_pool(&cx, pool.id).await;
    Ok(super::to(here(pool)))
}

/// `DELETE /pools/{pool}/rules/{rule}`. Owners and admins.
pub async fn destroy(
    cx: crate::edge::Intf,
    ip: ClientIp,
    access: ManagePool,
    Params(RulePath { rule }): Params<RulePath>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let rule = find(&cx, pool, rule).await?;
    cx.store.delete_access_rule(rule.id).await.map_err(server_error)?;
    tracing::info!(rule = %rule.uuid, "access rule deleted");
    crate::activity::pool(&cx, pool, access.user.id, Some(ip), Activity::AccessRuleDeleted { name: rule.name }).await;
    agents::push_pool(&cx, pool.id).await;
    Ok(super::to(here(pool)))
}

/// `PATCH /pools/{pool}/access-mode`. Owners and admins, in sudo mode: turning
/// default-deny on can cut machines off, turning it off opens the whole mesh.
pub async fn mode(
    cx: crate::edge::Intf,
    ip: ClientIp,
    _: crate::sudo::RecentlyConfirmed,
    access: ManagePool,
    input: Valid<AccessModeChange>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let mode: AccessMode = serde_json::from_value(serde_json::Value::String(input.mode.clone())).map_err(|_| laravel::abort(400))?;
    if pool.access_mode != mode {
        cx.store.set_access_mode(pool.id, mode).await.map_err(server_error)?;
        tracing::warn!(?mode, "access mode changed");
        crate::activity::pool(&cx, pool, access.user.id, Some(ip), Activity::AccessModeChanged { mode })
            .await;
        agents::push_pool(&cx, pool.id).await;
    }
    Ok(super::to(here(pool)))
}
