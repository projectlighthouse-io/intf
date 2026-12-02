//! The pool's main pages: overview, network map and activity feed.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use std::collections::HashMap;

use domain::{
    activity::{Activity, ActivityEvent, Actor},
    ids::{ActivityEventUuid, MachineId, MachineUuid},
    machines::{MachineFacts, MachineKind, MachineStatus, MachineWithPresence},
    mesh::{LinkPath, MachineMetric, MeshLink, TerminalEndReason},
    pools::Pool,
    store::{ActivityStore, JoinTokenStore, MachineStore, MeshLinkStore, MetricsStore, StoreError, TerminalStore},
    time::{Rfc3339, Timestamp},
    types::Label,
};
use serde::{Deserialize, Serialize};

use super::{pools::PoolSummary, server_error};
use crate::{access::PoolAccess, state::App};

use super::Result;

/// Everything the overview and network pages read about a pool, loaded once.
pub(crate) struct Snapshot {
    pub pool: Pool,
    pub machines: Vec<MachineWithPresence>,
    pub facts: HashMap<MachineId, MachineFacts>,
    pub latest: HashMap<MachineId, MachineMetric>,
    pub labels: HashMap<MachineId, Vec<Label>>,
    pub links: Vec<MeshLink>,
}

impl Snapshot {
    pub(crate) async fn load(app: &App, pool: &Pool) -> std::result::Result<Self, StoreError> {
        let machines = app.store.machines(pool.id).await?;
        let mut facts = HashMap::new();
        let mut latest = HashMap::new();
        let recent = Timestamp::now().minus(std::time::Duration::from_secs(300));
        for m in &machines {
            if let Some(f) = app.store.facts(m.machine.id).await? {
                facts.insert(m.machine.id, f);
            }
            if let Some(s) = app.store.metrics(m.machine.id, recent).await?.pop() {
                latest.insert(m.machine.id, s);
            }
        }
        let mut labels: HashMap<MachineId, Vec<Label>> = HashMap::new();
        for (id, label) in app.store.labels(pool.id).await? {
            labels.entry(id).or_default().push(label);
        }
        let links = app.store.links(pool.id).await?;
        Ok(Self { pool: pool.clone(), machines, facts, latest, labels, links })
    }

    fn hub(&self) -> Option<&MachineWithPresence> {
        self.pool.hub_machine_id.and_then(|id| self.machines.iter().find(|m| m.machine.id == id))
    }

    fn name(&self, id: MachineId) -> String {
        self.machines.iter().find(|m| m.machine.id == id).map(|m| m.machine.name.to_string()).unwrap_or_default()
    }

    /// A link is up when its last handshake is recent (WireGuard re-handshakes every two minutes).
    fn link_up(link: &MeshLink, now: Timestamp) -> bool {
        link.last_handshake_at.is_some_and(|t| t.0 >= now.0 - 180)
    }
}

fn hardware(kind: MachineKind) -> &'static str {
    match kind {
        MachineKind::Linux => "Linux machine",
        MachineKind::Mac => "Mac",
        MachineKind::RaspberryPi => "Raspberry Pi",
    }
}

/// Hardware line on a machine row.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "MachineFacts")]
pub struct RowFacts {
    hardware: &'static str,
    arch: String,
    os: String,
    vm: Option<String>,
}

/// Load on a machine row. `None`: the machine doesn't report it (yet).
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct Usage {
    cpu_pct: Option<f64>,
    mem_used_bytes: Option<i64>,
    mem_total_bytes: Option<i64>,
}

/// A machine's maintenance window, for its badge.
#[derive(Serialize, Clone, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct MaintenanceView {
    /// Ends by itself then; `None`: until turned off.
    until: Option<Rfc3339>,
    note: Option<String>,
    /// Only its hub link carries traffic.
    isolated: bool,
}

/// `machine`'s window, when it's in one now.
pub(crate) fn maintenance(machine: &domain::machines::Machine) -> Option<MaintenanceView> {
    machine.in_maintenance(Timestamp::now()).then(|| MaintenanceView {
        until: machine.maintenance_until.map(Rfc3339),
        note: machine.maintenance_note.clone(),
        isolated: machine.isolated,
    })
}

/// One machine on the overview.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct MachineRow {
    uuid: MachineUuid,
    name: String,
    kind: MachineKind,
    status: MachineStatus,
    labels: Vec<Label>,
    is_hub: bool,
    location: Option<String>,
    public_ip: Option<String>,
    behind_nat: bool,
    mesh_ip: String,
    facts: RowFacts,
    usage: Usage,
    maintenance: Option<MaintenanceView>,
}

/// Used and total.
#[derive(Serialize, Default, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct Capacity {
    used: i64,
    total: i64,
}

/// CPU across the pool.
#[derive(Serialize)]
pub struct Cpu {
    cores: i64,
    in_use: f64,
}

/// The mesh at a glance.
#[derive(Serialize)]
pub struct Mesh {
    up: usize,
    total: usize,
    last_handshake_at: Option<Rfc3339>,
}

/// One link on the overview.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "MeshLinkRow")]
pub struct LinkRow {
    up: bool,
    from: String,
    to: String,
    path: LinkPath,
    to_hub: bool,
    last_handshake_at: Option<Rfc3339>,
    /// Mean of the last ping; `None` until someone pings.
    latency_ms: Option<f64>,
}

/// A machine that's offline, and what we know about why.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct OfflineMachine {
    uuid: MachineUuid,
    name: String,
    kind: MachineKind,
    last_handshake_at: Rfc3339,
    last_endpoint: Option<String>,
    unreachable_from: Vec<String>,
    cause: OfflineCause,
    /// Set when an alert went out. Alerts ship later; always `None` for now.
    alert: Option<OfflineAlert>,
}

/// Why we think a machine is offline, worked out from what the hub can see.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "models.ts")]
pub enum OfflineCause {
    /// It went quiet on its own.
    LostPowerOrNetwork,
    /// The hub is down, so nothing behind NAT can be reached.
    HubUnreachable,
    /// Not enough to tell.
    Unknown,
}

/// Where an offline alert went.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct OfflineAlert {
    targets: Vec<String>,
    sent_at: Rfc3339,
}

/// Props for `pools/show`.
#[derive(Serialize)]
pub struct ShowPage {
    pool: PoolSummary,
    cpu: Cpu,
    memory: Capacity,
    disk: Capacity,
    mesh: Mesh,
    machines: Vec<MachineRow>,
    links: Vec<LinkRow>,
    offline: Vec<OfflineMachine>,
    next_ips: Vec<String>,
}

/// `GET /pools/{pool}`.
pub async fn show(cx: crate::edge::Intf, access: PoolAccess) -> Result<inertia::Page> {
    let s = Snapshot::load(&cx, &access.pool).await.map_err(server_error)?;
    let now = Timestamp::now();
    let hub = s.hub().map(|h| h.machine.id);

    let mut cpu = Cpu { cores: 0, in_use: 0.0 };
    let (mut memory, mut disk) = (Capacity::default(), Capacity::default());
    let rows = s
        .machines
        .iter()
        .map(|m| {
            let id = m.machine.id;
            let f = s.facts.get(&id);
            let l = s.latest.get(&id);
            let cores = f.and_then(|f| f.cpu_cores).unwrap_or(0);
            let pct = l.and_then(|l| l.cpu_pct);
            cpu.cores += i64::from(cores);
            cpu.in_use += f64::from(cores) * pct.unwrap_or(0.0) / 100.0;
            let mem_total = f.and_then(|f| f.memory_bytes).map(|b| b.0);
            let mem_used = l.and_then(|l| l.mem_used_bytes).map(|b| b.0);
            memory.used += mem_used.unwrap_or(0);
            memory.total += mem_total.unwrap_or(0);
            disk.used += l.and_then(|l| l.disk_used_bytes).map_or(0, |b| b.0);
            disk.total += f.and_then(|f| f.disk_bytes).map_or(0, |b| b.0);
            MachineRow {
                maintenance: maintenance(&m.machine),
                uuid: m.machine.uuid,
                name: m.machine.name.to_string(),
                kind: m.machine.kind,
                status: m.machine.status,
                labels: s.labels.get(&id).cloned().unwrap_or_default(),
                is_hub: hub == Some(id),
                location: m.machine.location.clone(),
                public_ip: m.presence.public_ip.map(|ip| ip.to_string()),
                behind_nat: m.presence.behind_nat,
                mesh_ip: m.machine.mesh_ip.to_string(),
                facts: RowFacts {
                    hardware: hardware(m.machine.kind),
                    arch: f
                        .and_then(|f| f.arch)
                        .and_then(|a| serde_json::to_value(a).ok())
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    os: f.and_then(|f| f.os.clone()).unwrap_or_default(),
                    vm: None,
                },
                usage: Usage { cpu_pct: pct.map(two_decimals), mem_used_bytes: mem_used, mem_total_bytes: mem_total },
            }
        })
        .collect();
    cpu.in_use = (cpu.in_use * 10.0).round() / 10.0;

    let links: Vec<LinkRow> = s
        .links
        .iter()
        .map(|l| {
            // Shown from the spoke towards the hub.
            let (from, to) = if Some(l.machine_a_id) == hub {
                (l.machine_b_id, l.machine_a_id)
            } else {
                (l.machine_a_id, l.machine_b_id)
            };
            LinkRow {
                up: Snapshot::link_up(l, now),
                from: s.name(from),
                to: s.name(to),
                path: l.path,
                to_hub: Some(to) == hub,
                last_handshake_at: l.last_handshake_at.map(Rfc3339),
                latency_ms: l.latency_ms.map(|m| (m.0 * 10.0).round() / 10.0),
            }
        })
        .collect();
    let mesh = Mesh {
        up: links.iter().filter(|l| l.up).count(),
        total: links.len(),
        last_handshake_at: s.links.iter().filter_map(|l| l.last_handshake_at).max().map(Rfc3339),
    };

    let hub_down = s.hub().is_some_and(|h| h.machine.status == MachineStatus::Offline);
    let offline = s
        .machines
        .iter()
        .filter(|m| m.machine.status == MachineStatus::Offline)
        .map(|m| {
            let cause = if Some(m.machine.id) != hub && hub_down {
                OfflineCause::HubUnreachable
            } else {
                OfflineCause::LostPowerOrNetwork
            };
            let seen = m.presence.last_handshake_at.or(m.presence.last_seen_at).unwrap_or(m.machine.created_at);
            OfflineMachine {
                uuid: m.machine.uuid,
                name: m.machine.name.to_string(),
                kind: m.machine.kind,
                last_handshake_at: Rfc3339(seen),
                last_endpoint: m.presence.public_ip.map(|ip| ip.to_string()),
                unreachable_from: if Some(m.machine.id) == hub {
                    vec![]
                } else {
                    s.hub().map(|h| h.machine.name.to_string()).into_iter().collect()
                },
                cause,
                alert: None,
            }
        })
        .collect();

    let taken: Vec<_> = s.machines.iter().map(|m| m.machine.mesh_ip.0).collect();
    let next_ips =
        s.pool.mesh_cidr.0.hosts().filter(|ip| !taken.contains(ip)).take(3).map(|ip| ip.to_string()).collect();
    Ok(inertia::render(
        "pools/show",
        ShowPage {
            pool: super::pools::summary(&s.pool, &s.machines),
            cpu,
            memory,
            disk,
            mesh,
            machines: rows,
            links,
            offline,
            next_ips,
        },
    ))
}

/// A machine on the map.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "network.ts", rename = "MeshNode")]
pub struct Node {
    uuid: MachineUuid,
    name: String,
    kind: MachineKind,
    mesh_ip: String,
    public_ip: Option<String>,
    is_hub: bool,
    up: bool,
    site: Option<String>,
    /// Packets its firewall dropped for no rule, since its agent started.
    dropped: i64,
    maintenance: Option<MaintenanceView>,
}

/// A link on the map.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "network.ts")]
pub struct NetworkLink {
    a: MachineUuid,
    b: MachineUuid,
    a_name: String,
    b_name: String,
    up: bool,
    path: LinkPath,
    busy: bool,
    /// `false`: no access rule lets any traffic use this link, so it's greyed out.
    allowed: bool,
    endpoints: Vec<String>,
    /// Mean of the last ping; `None` until someone pings.
    latency_ms: Option<f64>,
    tx_bytes: i64,
    rx_bytes: i64,
    last_handshake_at: Option<Rfc3339>,
}

/// A network several machines share, such as a home router.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "network.ts")]
pub struct MeshSite {
    key: String,
    name: String,
    public_ip: String,
    nat: bool,
}

/// Props for `pools/network`.
#[derive(Serialize)]
pub struct NetworkPage {
    pool: PoolSummary,
    nodes: Vec<Node>,
    /// Shared networks (a home router). Not detected yet.
    sites: Vec<MeshSite>,
    links: Vec<NetworkLink>,
    handshake_every_s: u32,
    keepalive_s: u32,
}

/// `GET /pools/{pool}/network`.
pub async fn network(cx: crate::edge::Intf, access: PoolAccess) -> Result<inertia::Page> {
    let s = Snapshot::load(&cx, &access.pool).await.map_err(server_error)?;
    let now = Timestamp::now();
    let hub = s.hub().map(|h| h.machine.id);
    let access = crate::mesh::Access::load(&cx.store, s.pool.id).await.map_err(server_error)?;
    let members = access.members(&s.machines);
    let firewalls = domain::store::AccessStore::firewall_states(&cx.store, s.pool.id).await.map_err(server_error)?;
    let linked = |a: MachineId, b: MachineId| domain::access::linked(s.pool.access_mode, &access.rules, &members, a, b);
    // A hub link carries all of its other end's traffic: it's in use when that machine may
    // exchange anything with anyone. A direct link carries only its two ends'.
    let allowed = |a: MachineId, b: MachineId| match hub {
        Some(h) if h == a || h == b => {
            let other = if h == a { b } else { a };
            s.machines.iter().any(|m| m.machine.id != other && linked(m.machine.id, other))
        }
        _ => linked(a, b),
    };
    let uuid_of = |id: MachineId| s.machines.iter().find(|m| m.machine.id == id).map(|m| m.machine.uuid);
    let nodes = s
        .machines
        .iter()
        .map(|m| Node {
            uuid: m.machine.uuid,
            name: m.machine.name.to_string(),
            kind: m.machine.kind,
            mesh_ip: m.machine.mesh_ip.to_string(),
            public_ip: m.presence.public_ip.map(|ip| ip.to_string()),
            is_hub: hub == Some(m.machine.id),
            up: m.machine.status == MachineStatus::Online,
            site: None,
            dropped: firewalls.iter().find(|f| f.machine_id == m.machine.id).map_or(0, |f| f.dropped_packets),
            maintenance: maintenance(&m.machine),
        })
        .collect();
    let hub_endpoint = s.hub().and_then(|h| h.presence.public_ip).map(|ip| format!("{ip}:{}", s.pool.wg_port.0));
    let links = s
        .links
        .iter()
        .filter_map(|l| {
            Some(NetworkLink {
                a: uuid_of(l.machine_a_id)?,
                b: uuid_of(l.machine_b_id)?,
                a_name: s.name(l.machine_a_id),
                b_name: s.name(l.machine_b_id),
                up: Snapshot::link_up(l, now),
                path: l.path,
                busy: l.updated_at.0 >= now.0 - 60 && l.rx_bytes.0 + l.tx_bytes.0 > 0,
                allowed: allowed(l.machine_a_id, l.machine_b_id),
                endpoints: hub_endpoint.clone().into_iter().collect(),
                latency_ms: l.latency_ms.map(|m| (m.0 * 10.0).round() / 10.0),
                tx_bytes: l.tx_bytes.0,
                rx_bytes: l.rx_bytes.0,
                last_handshake_at: l.last_handshake_at.map(Rfc3339),
            })
        })
        .collect();
    Ok(inertia::render(
        "pools/network",
        NetworkPage {
            pool: super::pools::summary(&s.pool, &s.machines),
            nodes,
            sites: vec![],
            links,
            handshake_every_s: 120,
            keepalive_s: s.pool.keepalive_secs.0,
        },
    ))
}

/// `?filter=&before=` on the activity page.
#[derive(Deserialize)]
pub struct ActivityQuery {
    #[serde(default)]
    filter: ActivityFilter,
    #[serde(default)]
    before: Option<ActivityEventUuid>,
}

/// Which events the feed shows.
#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "activity.ts")]
pub enum ActivityFilter {
    /// Everything.
    #[default]
    All,
    /// Joins, leaves, online and offline.
    Machines,
    /// The pool and its links.
    Mesh,
    /// Terminals and join tokens.
    Security,
}

/// A machine an event is about.
#[derive(Serialize, Clone, ts_rs::TS)]
#[ts(export, export_to = "activity.ts")]
pub struct MachineRef {
    uuid: MachineUuid,
    name: String,
}

/// Where an alert about the event went.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "activity.ts")]
pub enum AlertChannel {
    /// By email.
    Email,
    /// To a Discord webhook.
    Discord,
    /// To a Slack webhook.
    Slack,
    /// To an ntfy topic.
    Ntfy,
    /// To a webhook.
    Webhook,
}

/// The channels an event was alerted to (sent or still trying).
async fn alerted(app: &App, event: domain::ids::ActivityEventId) -> Vec<AlertChannel> {
    use domain::alerts::ChannelKind;
    let kinds = domain::store::AlertStore::delivered_to(&app.store, event).await.unwrap_or_default();
    kinds
        .into_iter()
        .map(|k| match k {
            ChannelKind::Email => AlertChannel::Email,
            ChannelKind::Discord => AlertChannel::Discord,
            ChannelKind::Slack => AlertChannel::Slack,
            ChannelKind::Ntfy => AlertChannel::Ntfy,
            ChannelKind::Webhook => AlertChannel::Webhook,
        })
        .collect()
}

/// How someone signed in.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "activity.ts")]
pub enum SignInMethod {
    /// Email and password.
    Password,
    /// A passkey.
    Passkey,
    /// GitHub.
    Github,
    /// Google.
    Google,
}

/// Dot colour for events the server words itself.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "activity.ts")]
pub enum Tone {
    /// Good news.
    Ok,
    /// Needs a look.
    Warn,
    /// Notable.
    Ink,
    /// Routine.
    Idle,
}

/// What happened. Each kind carries its own data, so the UI never parses strings.
#[derive(Serialize, ts_rs::TS)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
#[ts(export, export_to = "activity.ts")]
#[allow(missing_docs)] // field names say it; the variant docs say when
pub enum EventBody {
    /// A web terminal was opened.
    TerminalOpened { unix_user: String, duration_s: Option<i64> },
    /// A machine came back.
    MachineOnline { offline_s: Option<i64>, via: Option<String>, reason: Option<String>, alerted: Vec<AlertChannel> },
    /// A machine went quiet.
    MachineOffline { silent_s: i64, last_endpoint: Option<String>, alerted: Vec<AlertChannel> },
    /// A machine joined.
    MachineJoined { token_name: String, mesh_ip: String, peers_updated: usize },
    /// A join token was made.
    JoinTokenCreated { token_name: String, single_use: bool, ttl_s: i64 },
    /// The pool's mesh keys were rotated.
    KeysRotated { machines: usize, recovered_ms: u64 },
    /// Someone signed in from a browser not seen before.
    SignedInNewDevice { device: String, place: String, method: SignInMethod },
    /// Everything else (renames, hub changes, removals, …), worded by the server.
    Other { text: String, tone: Tone },
}

/// One event, as the feed shows it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "activity.ts", rename = "ActivityEvent")]
pub struct EventView {
    uuid: ActivityEventUuid,
    at: Rfc3339,
    /// Display name of who did it, when a person did.
    actor: Option<String>,
    machine: Option<MachineRef>,
    #[serde(flatten)]
    body: EventBody,
}

/// Events per page.
const PAGE: u32 = 25;

/// `GET /pools/{pool}/activity`.
pub async fn activity(
    cx: crate::edge::Intf,
    access: PoolAccess,
    Query(q): Query<ActivityQuery>,
) -> Result<inertia::Page> {
    let pool = &access.pool;
    let before = match q.before {
        Some(uuid) => cx.store.activity_event(uuid).await.map_err(server_error)?.map(|e| e.id),
        None => None,
    };
    let events = cx.store.pool_activity(pool.id, before, PAGE + 1).await.map_err(server_error)?;
    let has_older = events.len() > PAGE as usize;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let filter = q.filter;
    let mut views = Vec::new();
    for e in events.into_iter().take(PAGE as usize) {
        if filter == ActivityFilter::All || category(&e.activity) == Some(filter) {
            views.push(view(&cx, &machines, e).await);
        }
    }
    let summary = super::pools::summary(pool, &machines);
    // Props for `pools/activity`: `events` merges into what the page has when "Load older"
    // asks for more.
    let mut props = inertia::Props::new();
    props.insert("pool", summary);
    props.insert("filter", filter);
    props.insert("events", inertia::merge(views));
    props.insert("has_older", has_older);
    Ok(inertia::render("pools/activity", props))
}

/// The filter an event falls under.
fn category(a: &Activity) -> Option<ActivityFilter> {
    Some(match a {
        Activity::MachineJoined { .. }
        | Activity::MachineJoinFailed { .. }
        | Activity::MachineOnline { .. }
        | Activity::MachineOffline { .. }
        | Activity::MachineRenamed { .. }
        | Activity::MachineRemoved
        | Activity::MaintenanceStarted { .. }
        | Activity::MaintenanceEnded { .. }
        | Activity::AgentRestartRequested
        | Activity::RebootRequested
        | Activity::AgentUpdated { .. } => ActivityFilter::Machines,
        Activity::RolloutStarted { .. } => ActivityFilter::Mesh,
        Activity::HubChanged { .. }
        | Activity::PoolKeysRotated
        | Activity::PingSent { .. }
        | Activity::PoolCreated
        | Activity::PoolRenamed { .. }
        | Activity::PoolDeleted => ActivityFilter::Mesh,
        Activity::TerminalOpened { .. }
        | Activity::TerminalClosed { .. }
        | Activity::JoinTokenCreated { .. }
        | Activity::JoinTokenRevoked { .. }
        | Activity::SignedIn { .. }
        | Activity::SignedOut
        | Activity::PasswordChanged
        | Activity::TwoFactorEnabled
        | Activity::TwoFactorDisabled
        | Activity::PasskeyAdded
        | Activity::PasskeyRemoved
        | Activity::ApiTokenCreated { .. }
        | Activity::ApiTokenRevoked
        | Activity::AccessRuleAdded { .. }
        | Activity::AccessRuleChanged { .. }
        | Activity::AccessRuleDeleted { .. }
        | Activity::AccessModeChanged { .. } => ActivityFilter::Security,
        Activity::TeamCreated => return None,
    })
}

async fn view(app: &App, machines: &[MachineWithPresence], e: ActivityEvent) -> EventView {
    let machine_ref = |id: MachineId| {
        machines
            .iter()
            .find(|m| m.machine.id == id)
            .map(|m| MachineRef { uuid: m.machine.uuid, name: m.machine.name.to_string() })
    };
    let machine = e.machine_id.and_then(machine_ref);
    let actor = match e.actor {
        Actor::User(id) => domain::store::TeamStore::display_name(&app.store, id).await.ok().flatten(),
        Actor::Agent(_) | Actor::System => None,
    };
    let other = |text: String, tone: Tone| EventBody::Other { text, tone };
    let body = match &e.activity {
        Activity::TerminalOpened { session } => {
            let s = app.store.terminal(*session).await.ok().flatten();
            let duration_s = s.as_ref().and_then(|s| s.ended_at.map(|end| end.0 - s.started_at.0));
            EventBody::TerminalOpened { unix_user: s.map(|s| s.unix_user).unwrap_or_default(), duration_s }
        }
        Activity::MachineOnline { offline_since } => EventBody::MachineOnline {
            offline_s: offline_since.map(|t| (e.created_at.0 - t.0).max(0)),
            via: None,
            reason: None,
            alerted: alerted(app, e.id).await,
        },
        Activity::MachineOffline { last_handshake_at } => EventBody::MachineOffline {
            silent_s: last_handshake_at.map_or(0, |t| (e.created_at.0 - t.0).max(0)),
            last_endpoint: None,
            alerted: alerted(app, e.id).await,
        },
        Activity::MachineJoined { token } => {
            let mesh_ip = e
                .machine_id
                .and_then(|id| machines.iter().find(|m| m.machine.id == id))
                .map(|m| m.machine.mesh_ip.to_string());
            EventBody::MachineJoined {
                token_name: token_name(app, *token).await,
                mesh_ip: mesh_ip.unwrap_or_default(),
                peers_updated: machines.len().saturating_sub(1),
            }
        }
        Activity::JoinTokenCreated { token } => {
            let t = app.store.find_join_token_by_uuid(*token).await.ok().flatten();
            let (token_name, single_use, ttl_s) =
                t.map_or((String::new(), true, 0), |t| (t.name, t.max_uses == 1, t.expires_at.0 - t.created_at.0));
            EventBody::JoinTokenCreated { token_name, single_use, ttl_s }
        }
        Activity::PoolKeysRotated => EventBody::KeysRotated { machines: machines.len(), recovered_ms: 0 },
        Activity::PoolCreated => other("created the pool".into(), Tone::Ink),
        Activity::PoolRenamed { from, to } => other(format!("renamed the pool from {from} to {to}"), Tone::Idle),
        Activity::PoolDeleted => other("deleted the pool".into(), Tone::Warn),
        Activity::HubChanged { to, .. } => {
            let name = machines
                .iter()
                .find(|m| m.machine.uuid == *to)
                .map_or_else(|| "a machine".to_owned(), |m| m.machine.name.to_string());
            other(format!("made {name} the hub"), Tone::Ink)
        }
        Activity::JoinTokenRevoked { token } => {
            other(format!("revoked join token “{}”", token_name(app, *token).await), Tone::Idle)
        }
        Activity::MachineJoinFailed { code, .. } => {
            let code = serde_json::to_value(code).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
            other(format!("a machine couldn't join ({code})"), Tone::Warn)
        }
        Activity::MachineRenamed { from, to } => other(format!("renamed {from} to {to}"), Tone::Idle),
        Activity::MachineRemoved => other("removed a machine".into(), Tone::Warn),
        Activity::PingSent { .. } => other("pinged a machine".into(), Tone::Idle),
        Activity::TerminalClosed { reason, .. } => {
            // A web terminal session ending; never confused with signing out of the panel.
            let text = match reason {
                TerminalEndReason::Closed => "closed a terminal",
                TerminalEndReason::IdleTimeout => "had a terminal closed for being idle",
                TerminalEndReason::Disconnected => "disconnected from a terminal",
                TerminalEndReason::MachineOffline => "lost a terminal: the machine went offline",
            };
            other(text.into(), Tone::Idle)
        }
        Activity::SignedIn { method, device: Some(device), new_device: true } => EventBody::SignedInNewDevice {
            device: device.clone(),
            place: e.ip.map(|ip| ip.to_string()).unwrap_or_default(),
            method: match method {
                domain::activity::SignInMethod::Password => SignInMethod::Password,
                domain::activity::SignInMethod::Passkey => SignInMethod::Passkey,
                domain::activity::SignInMethod::Github => SignInMethod::Github,
                domain::activity::SignInMethod::Google => SignInMethod::Google,
            },
        },
        Activity::SignedIn { method, .. } => other(
            match method {
                domain::activity::SignInMethod::Password => "signed in to the panel".into(),
                domain::activity::SignInMethod::Passkey => "signed in to the panel with a passkey".into(),
                domain::activity::SignInMethod::Github => "signed in to the panel with GitHub".into(),
                domain::activity::SignInMethod::Google => "signed in to the panel with Google".into(),
            },
            Tone::Idle,
        ),
        Activity::SignedOut => other("signed out of the panel".into(), Tone::Idle),
        Activity::PasswordChanged => other("changed their password".into(), Tone::Idle),
        Activity::TwoFactorEnabled => other("turned on two-factor".into(), Tone::Ok),
        Activity::TwoFactorDisabled => other("turned off two-factor".into(), Tone::Warn),
        Activity::PasskeyAdded => other("added a passkey".into(), Tone::Idle),
        Activity::PasskeyRemoved => other("removed a passkey".into(), Tone::Idle),
        Activity::ApiTokenCreated { name } => other(format!("created API token “{name}”"), Tone::Idle),
        Activity::ApiTokenRevoked => other("revoked an API token".into(), Tone::Idle),
        Activity::TeamCreated => other("created the team".into(), Tone::Ink),
        Activity::MaintenanceStarted { until, isolated } => {
            let until = until.map_or_else(
                || " until it's turned off".to_owned(),
                |t| format!(" until {} UTC", t.to_rfc3339().get(11..16).unwrap_or_default()),
            );
            let isolated = if *isolated { ", isolated to its hub link" } else { "" };
            other(format!("put a machine in maintenance{until}{isolated}"), Tone::Warn)
        }
        Activity::MaintenanceEnded { expired: true } => {
            other("ended a machine's maintenance at its end time".into(), Tone::Idle)
        }
        Activity::RolloutStarted { version, machines } => {
            other(format!("started updating {machines} agents to {version}"), Tone::Ink)
        }
        Activity::AgentUpdated { version } => other(format!("agent updated to {version}"), Tone::Ok),
        Activity::AgentRestartRequested => other("restarted a machine's agent".into(), Tone::Idle),
        Activity::RebootRequested => other("rebooted a machine".into(), Tone::Warn),
        Activity::MaintenanceEnded { expired: false } => other("took a machine out of maintenance".into(), Tone::Idle),
        Activity::AccessRuleAdded { name, .. } => other(format!("added access rule “{name}”"), Tone::Ink),
        Activity::AccessRuleChanged { name, .. } => other(format!("changed access rule “{name}”"), Tone::Idle),
        Activity::AccessRuleDeleted { name } => other(format!("deleted access rule “{name}”"), Tone::Warn),
        Activity::AccessModeChanged { mode: domain::access::AccessMode::DefaultDeny } => {
            other("turned on default-deny: only traffic a rule allows crosses the mesh".into(), Tone::Warn)
        }
        Activity::AccessModeChanged { mode: domain::access::AccessMode::AllowAll } => {
            other("turned off default-deny: every machine reaches every other".into(), Tone::Warn)
        }
    };
    EventView { uuid: e.uuid, at: Rfc3339(e.created_at), actor, machine, body }
}

async fn token_name(app: &App, token: domain::ids::JoinTokenUuid) -> String {
    app.store
        .find_join_token_by_uuid(token)
        .await
        .ok()
        .flatten()
        .map(|t| t.name)
        .unwrap_or_else(|| "a deleted token".into())
}

/// A percentage to two decimals: enough for an idle server's `0.07`; the UI picks how many to show.
pub(crate) fn two_decimals(pct: f64) -> f64 {
    (pct * 100.0).round() / 100.0
}
