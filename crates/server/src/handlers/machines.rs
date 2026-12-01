//! One machine: its page, editing, removal and pings.

use std::time::Duration;

use domain::{
    activity::{Activity, Actor},
    ids::{MachineUuid, UserId},
    machines::{MachineEdit, MachineStatus, MachineWithPresence},
    mesh::{LinkPath, MachinePair},
    store::{MachineStore, MeshLinkStore, MetricsStore, PingStore, PoolStore, StoreError},
    time::{Rfc3339, Timestamp},
    types::{Label, Slug},
};
use route::{Body, Cx, IntoResponse, Json, Query, Redirect, http::Response, http::StatusCode};
use serde::{Deserialize, Serialize};
use validate::Valid;

use super::{invalid, limited, server_error};
use crate::{
    access::MachineAccess,
    agents,
    client_ip::ClientIp,
    rate_limit::{Feature, Subject},
    requests::machines::{EditMachine, NewPing},
    state::App,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Packets per ping run.
const PING_COUNT: u8 = 4;

/// How far back the resource sparklines go.
const SERIES: Duration = Duration::from_secs(60 * 60);

fn store_error(e: StoreError) -> Response<Body> {
    match e {
        StoreError::NotFound => StatusCode::NOT_FOUND.into_response(),
        StoreError::Taken("name") => invalid("name", "Another machine in this pool has that name."),
        other => server_error(other),
    }
}

/// The pool, for the header.
#[derive(Serialize)]
pub struct PoolLink {
    uuid: domain::ids::PoolUuid,
    name: String,
    slug: Slug,
}

/// The machine, as the page shows it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct MachineDetail {
    /// Its maintenance window, when in one.
    maintenance: Option<crate::handlers::pool_pages::MaintenanceView>,
    uuid: MachineUuid,
    name: String,
    hostname: String,
    kind: domain::machines::MachineKind,
    status: MachineStatus,
    hardware: String,
    memory_total_bytes: Option<i64>,
    location: Option<String>,
    mesh_ip: String,
    uptime_seconds: Option<u64>,
    seen_from: Option<String>,
    behind_nat: bool,
    public_key: String,
    arch: String,
    os: String,
    kernel: String,
    agent_version: String,
    labels: Vec<Label>,
    note: Option<String>,
    is_hub: bool,
    can_be_hub: bool,
}

/// CPU now and over the last hour.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "CpuUse")]
pub struct Cpu {
    pct: Option<f64>,
    cores: i32,
    load_1m: Option<f64>,
    series: Vec<f64>,
}

/// Memory now and over the last hour.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "MemoryUse")]
pub struct Memory {
    used_bytes: Option<i64>,
    total_bytes: Option<i64>,
    swap_used_bytes: Option<i64>,
    series: Vec<f64>,
}

/// Disk now.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts", rename = "DiskUse")]
pub struct Disk {
    used_bytes: Option<i64>,
    total_bytes: Option<i64>,
    smart_ok: Option<bool>,
}

/// Temperature, where the machine reports one.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct Temperature {
    celsius: f64,
    throttled: bool,
    series: Vec<f64>,
}

/// The resources card.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct Resources {
    cpu: Cpu,
    memory: Memory,
    disk: Disk,
    temperature: Option<Temperature>,
}

/// Another machine this one talks to.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "models.ts")]
pub struct PeerRow {
    name: String,
    mesh_ip: String,
    is_hub: bool,
    path: LinkPath,
    relation: PeerRelation,
    endpoint: Option<String>,
    keepalive_secs: Option<u32>,
    tx_bytes: i64,
    rx_bytes: i64,
    last_handshake_at: Option<Rfc3339>,
}

/// How this machine reaches a peer.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "models.ts")]
pub enum PeerRelation {
    /// It dials the peer (the hub).
    ConnectsOut,
    /// The peer dials it (seen from the hub).
    ConnectsIn,
    /// Both on one LAN.
    SameNetwork,
    /// Through the hub.
    ViaHub,
    /// Through a relay.
    Relayed,
}

/// One ping reply.
#[derive(Serialize)]
pub struct Reply {
    seq: usize,
    ms: Option<f64>,
}

/// The latest ping to this machine.
#[derive(Serialize)]
pub struct PingView {
    /// The machine it was sent from (a `ping_sources` value); `None` from the control plane.
    from: Option<MachineUuid>,
    replies: Vec<Reply>,
    count: i64,
    running: bool,
}

/// A machine to ping from.
#[derive(Serialize)]
pub struct Source {
    value: MachineUuid,
    label: String,
}

/// The agent log panel. Streaming agent logs comes later; empty for now.
#[derive(Serialize)]
pub struct Log {
    first_line: u32,
    lines: Vec<serde_json::Value>,
}

/// Props for `machines/show`.
#[derive(Serialize)]
pub struct ShowPage {
    pool: PoolLink,
    machine: MachineDetail,
    resources: Resources,
    peers: Vec<PeerRow>,
    log: Log,
    updates: Option<()>,
    ping: Option<PingView>,
    ping_sources: Vec<Source>,
    /// A dialog the URL asks for: `edit`, `remove` or `ping`.
    open: Option<&'static str>,
    /// CPU, memory and network over the range `?range=` picks (24 hours by default).
    history: crate::history::History,
    /// Its log sources and lines, filtered by the `log_…` query.
    logs: super::logs::LogsView,
}

/// `?range=` and the log filters on the machine page.
#[derive(Deserialize, Default)]
pub struct ShowQuery {
    #[serde(default)]
    range: crate::history::Range,
    #[serde(default)]
    log_q: Option<String>,
    #[serde(default)]
    log_level: Option<domain::logs::LogLevel>,
    #[serde(default)]
    log_since: super::logs::Since,
    #[serde(default)]
    log_source: Option<domain::ids::LogSourceUuid>,
}

impl ShowQuery {
    fn filters(&self) -> super::logs::Filters {
        super::logs::Filters {
            q: self.log_q.clone(),
            level: self.log_level,
            since: self.log_since,
            source: self.log_source,
        }
    }
}

fn hardware(kind: domain::machines::MachineKind) -> &'static str {
    match kind {
        domain::machines::MachineKind::Linux => "Linux machine",
        domain::machines::MachineKind::Mac => "Mac",
        domain::machines::MachineKind::RaspberryPi => "Raspberry Pi",
    }
}

async fn show_page(
    cx: &App,
    access: &MachineAccess,
    open: Option<&'static str>,
    q: ShowQuery,
) -> Result<inertia::Page<ShowPage>> {
    let range = q.range;
    let pool = &access.pool.pool;
    let m = &access.machine;
    let machines = cx.store.machines(pool.id).await.map_err(store_error)?;
    let me = machines.iter().find(|x| x.machine.id == m.id).ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
    let facts = cx.store.facts(m.id).await.map_err(store_error)?;
    let labels = cx
        .store
        .labels(pool.id)
        .await
        .map_err(store_error)?
        .into_iter()
        .filter(|(id, _)| *id == m.id)
        .map(|(_, l)| l)
        .collect();
    let samples = cx.store.metrics(m.id, Timestamp::now().minus(SERIES)).await.map_err(store_error)?;
    let links = cx.store.links(pool.id).await.map_err(store_error)?;
    let is_hub = pool.hub_machine_id == Some(m.id);

    let last = samples.last();
    let memory_total = facts.as_ref().and_then(|f| f.memory_bytes).map(|b| b.0);
    #[allow(clippy::cast_precision_loss)] // byte counts as chart points
    let resources = Resources {
        cpu: Cpu {
            pct: last.and_then(|s| s.cpu_pct).map(crate::handlers::pool_pages::two_decimals),
            cores: facts.as_ref().and_then(|f| f.cpu_cores).unwrap_or(0),
            load_1m: last.and_then(|s| s.load_1m),
            series: samples.iter().filter_map(|s| s.cpu_pct).collect(),
        },
        memory: Memory {
            used_bytes: last.and_then(|s| s.mem_used_bytes).map(|b| b.0),
            total_bytes: memory_total,
            swap_used_bytes: last.and_then(|s| s.swap_used_bytes).map(|b| b.0),
            // Percent of the machine's memory, so the chart's 0..100 scale fits.
            series: memory_total.filter(|t| *t > 0).map_or_else(Vec::new, |total| {
                samples.iter().filter_map(|s| s.mem_used_bytes).map(|b| b.0 as f64 * 100.0 / total as f64).collect()
            }),
        },
        disk: Disk {
            used_bytes: last.and_then(|s| s.disk_used_bytes).map(|b| b.0),
            total_bytes: facts.as_ref().and_then(|f| f.disk_bytes).map(|b| b.0),
            smart_ok: None,
        },
        temperature: last.and_then(|s| s.temp_c).map(|c| Temperature {
            celsius: c,
            throttled: false,
            series: samples.iter().filter_map(|s| s.temp_c).collect(),
        }),
    };

    let peers = machines
        .iter()
        // Everyone else is reachable: the hub directly, the rest through it.
        .filter(|o| o.machine.id != m.id)
        .map(|o| peer_row(pool, m.id, o, &links))
        .collect();

    let ping = match cx.store.latest_ping(m.id).await.map_err(store_error)? {
        None => None,
        Some(run) => {
            let from =
                run.from_machine_id.and_then(|id| machines.iter().find(|x| x.machine.id == id)).map(|x| x.machine.uuid);
            let replies = run
                .replies
                .as_ref()
                .map(|r| r.0.iter().enumerate().map(|(i, ms)| Reply { seq: i + 1, ms: *ms }).collect())
                .unwrap_or_default();
            Some(PingView { from, replies, count: run.sent, running: run.replies.is_none() })
        }
    };
    let ping_sources = machines
        .iter()
        .filter(|o| o.machine.id != m.id && o.machine.status == MachineStatus::Online)
        .map(|o| Source {
            value: o.machine.uuid,
            label: if pool.hub_machine_id == Some(o.machine.id) {
                format!("{} (hub)", o.machine.name)
            } else {
                o.machine.name.to_string()
            },
        })
        .collect();

    let fact =
        |f: fn(&domain::machines::MachineFacts) -> Option<String>| facts.as_ref().and_then(f).unwrap_or_default();
    let machine = MachineDetail {
        maintenance: crate::handlers::pool_pages::maintenance(&me.machine),
        uuid: m.uuid,
        name: m.name.to_string(),
        hostname: format!("{}.{}.intf", m.name, pool.slug),
        kind: m.kind,
        status: me.machine.status,
        hardware: hardware(m.kind).to_owned(),
        memory_total_bytes: memory_total,
        location: m.location.clone(),
        mesh_ip: m.mesh_ip.to_string(),
        // Only while it's up: a boot time from before it went offline says nothing now.
        uptime_seconds: facts
            .as_ref()
            .and_then(|f| f.booted_at)
            .filter(|_| me.machine.status == MachineStatus::Online)
            .and_then(|b| u64::try_from(Timestamp::now().0 - b.0).ok()),
        seen_from: me.presence.public_ip.map(|ip| ip.to_string()),
        behind_nat: me.presence.behind_nat,
        public_key: m.wg_public_key.to_string(),
        arch: fact(|f| f.arch.and_then(|a| serde_json::to_value(a).ok()).and_then(|v| v.as_str().map(str::to_owned))),
        os: fact(|f| f.os.clone()),
        kernel: fact(|f| f.kernel.clone()),
        agent_version: fact(|f| f.agent_version.as_ref().map(ToString::to_string)),
        labels,
        note: m.note.clone(),
        is_hub,
        can_be_hub: me.presence.public_ip.is_some() && !me.presence.behind_nat,
    };
    let mem_total = facts.as_ref().and_then(|f| f.memory_bytes).map(|b| b.0);
    let history = crate::history::load(cx, m.id, mem_total, range, Timestamp::now()).await.map_err(store_error)?;
    let logs = super::logs::view(cx, m, pool.log_retention_days, q.filters()).await.map_err(store_error)?;
    Ok(inertia::render(
        "machines/show",
        ShowPage {
            pool: PoolLink { uuid: pool.uuid, name: pool.name.clone(), slug: pool.slug.clone() },
            machine,
            resources,
            peers,
            log: Log { first_line: 0, lines: vec![] },
            updates: None,
            ping,
            ping_sources,
            open,
            history,
            logs,
        },
    ))
}

/// The other machine as seen from `me`: the hub directly, everyone else through it.
fn peer_row(
    pool: &domain::pools::Pool,
    me: domain::ids::MachineId,
    other: &MachineWithPresence,
    links: &[domain::mesh::MeshLink],
) -> PeerRow {
    let hub = pool.hub_machine_id;
    let direct = hub == Some(me) || hub == Some(other.machine.id);
    let link = MachinePair::new(me, other.machine.id)
        .and_then(|p| links.iter().find(|l| l.machine_a_id == p.a() && l.machine_b_id == p.b()));
    // Spokes connect out to the hub; every other pair talks through it.
    let relation = if hub == Some(other.machine.id) {
        PeerRelation::ConnectsOut
    } else if hub == Some(me) {
        PeerRelation::ConnectsIn
    } else {
        PeerRelation::ViaHub
    };
    // Link bytes are counted on the hub: from a spoke's side, sent and received swap.
    let (tx, rx) = link.map_or((0, 0), |l| (l.tx_bytes.0, l.rx_bytes.0));
    let (tx_bytes, rx_bytes) = if hub == Some(me) { (tx, rx) } else { (rx, tx) };
    PeerRow {
        name: other.machine.name.to_string(),
        mesh_ip: other.machine.mesh_ip.to_string(),
        is_hub: hub == Some(other.machine.id),
        path: if direct { LinkPath::Direct } else { LinkPath::ViaHub },
        relation,
        endpoint: other
            .presence
            .public_ip
            .filter(|_| hub == Some(other.machine.id))
            .map(|ip| format!("{ip}:{}", pool.wg_port.0)),
        keepalive_secs: (hub == Some(other.machine.id)).then_some(pool.keepalive_secs.0),
        tx_bytes,
        rx_bytes,
        last_handshake_at: link.and_then(|l| l.last_handshake_at).map(Rfc3339),
    }
}

/// `GET /pools/{pool}/machines/{machine}`.
pub async fn show(cx: Cx<App>, access: MachineAccess, Query(q): Query<ShowQuery>) -> Result<inertia::Page<ShowPage>> {
    show_page(&cx, &access, None, q).await
}

/// `GET …/edit`: the page with the edit dialog open.
pub async fn show_edit(cx: Cx<App>, access: MachineAccess) -> Result<inertia::Page<ShowPage>> {
    show_page(&cx, &access, Some("edit"), ShowQuery::default()).await
}

/// `GET …/remove`: the page with the remove dialog open.
pub async fn show_remove(cx: Cx<App>, access: MachineAccess) -> Result<inertia::Page<ShowPage>> {
    show_page(&cx, &access, Some("remove"), ShowQuery::default()).await
}

/// `GET …/ping`: the page with the ping popover open.
pub async fn show_ping(cx: Cx<App>, access: MachineAccess) -> Result<inertia::Page<ShowPage>> {
    show_page(&cx, &access, Some("ping"), ShowQuery::default()).await
}

fn here(access: &MachineAccess) -> String {
    format!("/pools/{}/machines/{}", access.pool.pool.uuid, access.machine.uuid)
}

/// `PATCH /pools/{pool}/machines/{machine}`: name, labels, note, hub.
pub async fn update(
    cx: Cx<App>,
    ip: ClientIp,
    access: MachineAccess,
    input: Valid<Json<EditMachine>>,
) -> Result<Redirect> {
    let pool = &access.pool.pool;
    let m = &access.machine;
    let name: Slug =
        input.name.trim().parse().map_err(|_| invalid("name", "Use lowercase letters, digits and '-'."))?;
    let labels = input
        .labels
        .iter()
        .map(|l| l.trim().parse::<Slug>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| invalid("labels", "Labels are lowercase letters, digits and '-'."))?;
    let note = input.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
    let edit = MachineEdit { name: name.clone(), note, location: m.location.clone(), labels };
    cx.store.edit_machine(m.id, edit).await.map_err(store_error)?;
    let user = access.pool.user.id;
    if name != m.name {
        crate::activity::pool(&cx, pool, user, Some(ip), Activity::MachineRenamed { from: m.name.clone(), to: name })
            .await;
    }

    let is_hub = pool.hub_machine_id == Some(m.id);
    if input.is_hub && !is_hub {
        let all = cx.store.machines(pool.id).await.map_err(store_error)?;
        let me = all.iter().find(|x| x.machine.id == m.id).ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
        if me.presence.public_ip.is_none() || me.presence.behind_nat {
            return Err(invalid("is_hub", "A hub needs a public IP the other machines can reach."));
        }
        cx.store.set_hub(pool.id, Some(m.id)).await.map_err(store_error)?;
        let from = pool.hub_machine_id.and_then(|id| all.iter().find(|x| x.machine.id == id)).map(|x| x.machine.uuid);
        crate::activity::pool(&cx, pool, user, Some(ip), Activity::HubChanged { from, to: m.uuid }).await;
        agents::push_pool(&cx, pool.id).await;
    } else if pool.access_mode == domain::access::AccessMode::DefaultDeny {
        // Labels pick which rules apply: firewalls may have changed.
        agents::push_pool(&cx, pool.id).await;
    }
    Ok(Redirect::to(here(&access)))
}

/// `DELETE /pools/{pool}/machines/{machine}`: off the mesh. Its agent is told to stop, its
/// credential stops working, and everyone else's config drops it.
pub async fn destroy(cx: Cx<App>, ip: ClientIp, access: MachineAccess) -> Result<Redirect> {
    let pool = &access.pool.pool;
    let m = &access.machine;
    cx.store.remove_machine(m.id, Timestamp::now()).await.map_err(store_error)?;
    cx.agents.goodbye(m.id, "removed from the pool").await;
    agents::push_pool(&cx, pool.id).await;
    crate::activity::pool(&cx, pool, access.pool.user.id, Some(ip), Activity::MachineRemoved).await;
    Ok(Redirect::to(format!("/pools/{}", pool.uuid)))
}

/// `POST …/pings`: ping this machine over the mesh from `from`. The result arrives when
/// the agent answers; the page reloads `ping` to show it. Limited by `[rate_limits] ping`.
pub async fn ping(cx: Cx<App>, ip: ClientIp, access: MachineAccess, input: Valid<Json<NewPing>>) -> Result<Redirect> {
    let pool = &access.pool.pool;
    let m = &access.machine;
    let user = access.pool.user.id;
    let who = Subject { ip: Some(ip.0), user: Some(user), ..Subject::default() };
    cx.limits.hit(Feature::Ping, &who).await.map_err(|e| limited("from", e))?;

    let from_uuid: MachineUuid = input.from.parse().map_err(|_| invalid("from", "Pick a machine to ping from."))?;
    let all = cx.store.machines(pool.id).await.map_err(store_error)?;
    let from = all
        .iter()
        .find(|x| x.machine.uuid == from_uuid && x.machine.id != m.id)
        .ok_or_else(|| invalid("from", "Pick another machine in this pool."))?;
    if !cx.agents.is_connected(from.machine.id).await {
        return Err(invalid("from", "That machine's agent isn't connected."));
    }
    let run = cx
        .store
        .start_ping(Some(from.machine.id), m.id, UserId(user), PING_COUNT, Timestamp::now())
        .await
        .map_err(server_error)?;
    // The run's id is the correlation id: the answer finishes the run in the store, on
    // whichever instance holds the agent's socket. No answer in time: the agent watch ends
    // it with every packet lost.
    let id = u64::try_from(run.id.0).map_err(server_error)?;
    cx.agents.send(from.machine.id, proto::ServerMessage::Ping { id, target: m.mesh_ip.0, count: PING_COUNT }).await;
    let event = domain::activity::NewActivity {
        team_id: pool.team_id,
        pool_id: Some(pool.id),
        machine_id: Some(m.id),
        actor: Actor::User(UserId(user)),
        activity: Activity::PingSent { run: run.uuid },
        ip: Some(domain::types::IpAddress(ip.0)),
    };
    if let Err(e) = domain::store::ActivityStore::record(&cx.store, event, Timestamp::now()).await {
        tracing::error!(error = %e, "activity log");
    }
    Ok(Redirect::to(here(&access)))
}
