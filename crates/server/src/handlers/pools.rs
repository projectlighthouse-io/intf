//! Pools: create, show, settings (name, ports, hub), delete.

use auth::Authed;
use domain::{
    activity::Activity,
    ids::{MachineUuid, PoolUuid, TeamId},
    ipam,
    machines::{MachineStatus, MachineWithPresence},
    pools::{NewPool as NewPoolRow, Pool, PoolNetwork, PoolSettings as Settings},
    store::{MachineStore, PoolStore, StoreError, TeamStore},
    time::Rfc3339,
    types::{Cidr, Port, Secs, Slug},
};
use route::{Body, Cx, IntoResponse, Json, Redirect, http::Response};
use serde::Serialize;
use teams::CurrentTeam;
use validate::Valid;

use super::{invalid, server_error};
use crate::{
    access::{ManagePool, PoolAccess, TeamRole},
    client_ip::ClientIp,
    requests::pools::{NewPool, PoolSettings},
    state::App,
    users::User,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Size of a pool's network when none is picked: 254 machines.
const DEFAULT_PREFIX: u8 = 24;

/// Slugs tried before giving up on a free one: `home`, `home-2` … `home-20`.
const SLUG_TRIES: u32 = 20;

fn store_error(e: StoreError) -> Response<Body> {
    match e {
        StoreError::NotFound => route::http::StatusCode::NOT_FOUND.into_response(),
        StoreError::Taken("mesh_cidr") => invalid("mesh_cidr", "Another pool in this team uses part of that network."),
        StoreError::Taken(field) => invalid(field, "That's taken."),
        StoreError::RangeFull => invalid("mesh_cidr", "The team's range is full. Pick a network."),
        StoreError::InUse(_) => invalid("pool", "Remove its machines first."),
        other => server_error(other),
    }
}

/// A pool as lists and headers show it.
#[derive(Serialize)]
pub struct PoolSummary {
    uuid: PoolUuid,
    name: String,
    slug: Slug,
    mesh_cidr: Cidr,
    /// `None` until a hub is set.
    hub_name: Option<String>,
    machine_count: usize,
}

pub(crate) fn summary(pool: &Pool, machines: &[MachineWithPresence]) -> PoolSummary {
    let hub_name = pool
        .hub_machine_id
        .and_then(|hub| machines.iter().find(|m| m.machine.id == hub))
        .map(|m| m.machine.name.to_string());
    PoolSummary {
        uuid: pool.uuid,
        name: pool.name.clone(),
        slug: pool.slug.clone(),
        mesh_cidr: pool.mesh_cidr,
        hub_name,
        machine_count: machines.len(),
    }
}

/// Props for `pools/create` (page built in floor 6).
#[derive(Serialize)]
pub struct CreatePage {
    /// What the network field starts with: the next free slice of the team's range.
    default_cidr: Option<Cidr>,
}

/// `GET /pools/create`. Behind `require_current_team`.
pub async fn create_page(cx: Cx<App>, current: CurrentTeam<TeamRole>) -> Result<inertia::Page<CreatePage>> {
    let Some(team) = current.as_ref() else { return Err(route::http::StatusCode::CONFLICT.into_response()) };
    let team = TeamId(team.team.id);
    let range = cx.store.mesh_range(team).await.map_err(store_error)?;
    let taken: Vec<_> = cx.store.pools(team).await.map_err(store_error)?.into_iter().map(|p| p.mesh_cidr.0).collect();
    let default_cidr = ipam::next_free_cidr(range.0, DEFAULT_PREFIX, &taken).map(Cidr);
    Ok(inertia::render("pools/create", CreatePage { default_cidr }))
}

/// `POST /pools`: in the current team. Owners and admins only.
pub async fn store(
    cx: Cx<App>,
    ip: ClientIp,
    user: Authed<User>,
    current: CurrentTeam<TeamRole>,
    input: Valid<Json<NewPool>>,
) -> Result<Redirect> {
    let Some(team) = current.as_ref() else { return Err(route::http::StatusCode::CONFLICT.into_response()) };
    if !team.role.manages_pools() {
        return Err(route::http::StatusCode::FORBIDDEN.into_response());
    }
    let network = match input.mesh_cidr.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => PoolNetwork::Next { prefix_len: DEFAULT_PREFIX },
        Some(text) => {
            let net: Cidr = text.parse().map_err(|_| invalid("mesh_cidr", "Write a network like 10.80.1.0/24."))?;
            ipam::check_pool_network(net.0).map_err(|e| invalid("mesh_cidr", e.to_string()))?;
            PoolNetwork::Exactly(net)
        }
    };
    let base = Slug::from_name(&input.name);
    let mut attempt = 1;
    let pool = loop {
        let slug = if attempt == 1 { base.clone() } else { base.numbered(attempt) };
        let new = NewPoolRow {
            team_id: TeamId(team.team.id),
            name: input.name.trim().to_owned(),
            slug,
            description: description(input.description.as_deref()),
            network,
        };
        match cx.store.create_pool(new, domain::time::Timestamp::now()).await {
            Err(StoreError::Taken("slug")) if attempt < SLUG_TRIES => attempt += 1,
            other => break other.map_err(store_error)?,
        }
    };
    crate::activity::pool(&cx, &pool, user.id, Some(ip), Activity::PoolCreated).await;
    Ok(Redirect::to(format!("/pools/{}", pool.uuid)))
}

fn description(text: Option<&str>) -> Option<String> {
    text.map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned)
}

/// One machine on the pool page. Usage and facts fill in with the agent (floors 4-5).
#[derive(Serialize)]
pub struct MachineRow {
    uuid: MachineUuid,
    name: String,
    kind: domain::machines::MachineKind,
    status: MachineStatus,
    is_hub: bool,
    location: Option<String>,
    public_ip: Option<String>,
    behind_nat: bool,
    mesh_ip: String,
}

/// Props for `pools/show`. Capacity, links and diagnosis come with the agent (floors 4-5).
#[derive(Serialize)]
pub struct ShowPage {
    pool: PoolSummary,
    machines: Vec<MachineRow>,
    /// The addresses the next machines will get, for the empty pool sketch.
    next_ips: Vec<String>,
}

/// `GET /pools/{pool}`.
pub async fn show(cx: Cx<App>, access: PoolAccess) -> Result<inertia::Page<ShowPage>> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(store_error)?;
    let taken: Vec<_> = machines.iter().map(|m| m.machine.mesh_ip.0).collect();
    let next_ips = pool.mesh_cidr.0.hosts().filter(|ip| !taken.contains(ip)).take(3).map(|ip| ip.to_string()).collect();
    let rows = machines
        .iter()
        .map(|m| MachineRow {
            uuid: m.machine.uuid,
            name: m.machine.name.to_string(),
            kind: m.machine.kind,
            status: m.machine.status,
            is_hub: pool.hub_machine_id == Some(m.machine.id),
            location: m.machine.location.clone(),
            public_ip: m.presence.public_ip.map(|ip| ip.to_string()),
            behind_nat: m.presence.behind_nat,
            mesh_ip: m.machine.mesh_ip.to_string(),
        })
        .collect();
    Ok(inertia::render("pools/show", ShowPage { pool: summary(pool, &machines), machines: rows, next_ips }))
}

/// The pool as the settings form edits it.
#[derive(Serialize)]
pub struct SettingsPool {
    uuid: PoolUuid,
    name: String,
    description: String,
    mesh_cidr: Cidr,
    listen_port: u16,
    keepalive_s: u32,
    hub_uuid: Option<MachineUuid>,
    keys_rotated_at: Option<Rfc3339>,
}

/// A machine the hub could be.
#[derive(Serialize)]
pub struct HubCandidate {
    uuid: MachineUuid,
    name: String,
    public_ip: Option<String>,
    behind_nat: bool,
    online: bool,
}

/// Props for `pools/settings`.
#[derive(Serialize)]
pub struct SettingsPage {
    pool: SettingsPool,
    machines: Vec<HubCandidate>,
    /// A dialog the URL asks for: `/settings/rotate-keys` opens `rotate`.
    open: Option<&'static str>,
}

async fn settings_page(
    cx: &App,
    access: &PoolAccess,
    open: Option<&'static str>,
) -> Result<inertia::Page<SettingsPage>> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(store_error)?;
    let hub_uuid =
        pool.hub_machine_id.and_then(|hub| machines.iter().find(|m| m.machine.id == hub)).map(|m| m.machine.uuid);
    let candidates = machines
        .iter()
        .map(|m| HubCandidate {
            uuid: m.machine.uuid,
            name: m.machine.name.to_string(),
            public_ip: m.presence.public_ip.map(|ip| ip.to_string()),
            behind_nat: m.presence.behind_nat,
            online: m.machine.status == MachineStatus::Online,
        })
        .collect();
    Ok(inertia::render(
        "pools/settings",
        SettingsPage {
            pool: SettingsPool {
                uuid: pool.uuid,
                name: pool.name.clone(),
                description: pool.description.clone().unwrap_or_default(),
                mesh_cidr: pool.mesh_cidr,
                listen_port: pool.wg_port.0,
                keepalive_s: pool.keepalive_secs.0,
                hub_uuid,
                keys_rotated_at: pool.keys_rotated_at.map(Rfc3339),
            },
            machines: candidates,
            open,
        },
    ))
}

/// `GET /pools/{pool}/settings`.
pub async fn settings(cx: Cx<App>, access: PoolAccess) -> Result<inertia::Page<SettingsPage>> {
    settings_page(&cx, &access, None).await
}

/// `GET /pools/{pool}/settings/rotate-keys`: the settings page with the rotate dialog open.
pub async fn settings_rotate(cx: Cx<App>, access: PoolAccess) -> Result<inertia::Page<SettingsPage>> {
    settings_page(&cx, &access, Some("rotate")).await
}

/// `PATCH /pools/{pool}/settings`. Owners and admins.
pub async fn update(
    cx: Cx<App>,
    ip: ClientIp,
    access: ManagePool,
    input: Valid<Json<PoolSettings>>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let port: u16 = input
        .listen_port
        .parse()
        .ok()
        .filter(|p| *p >= 1)
        .ok_or_else(|| invalid("listen_port", "Use a port from 1 to 65535."))?;
    let keepalive: u32 = input
        .keepalive_s
        .parse()
        .ok()
        .filter(|k| (1..=3600).contains(k))
        .ok_or_else(|| invalid("keepalive_s", "Use 1 to 3600 seconds."))?;

    // A hub must be one of the pool's machines with a public address the others can reach.
    let machines = cx.store.machines(pool.id).await.map_err(store_error)?;
    let hub = match input.hub_uuid {
        None => None,
        Some(uuid) => {
            let m = machines
                .iter()
                .find(|m| m.machine.uuid == uuid)
                .ok_or_else(|| invalid("hub_uuid", "That machine isn't in this pool."))?;
            if m.presence.public_ip.is_none() || m.presence.behind_nat {
                return Err(invalid("hub_uuid", "A hub needs a public IP the other machines can reach."));
            }
            Some(m)
        }
    };

    let name = input.name.trim().to_owned();
    let slug = if name == pool.name { pool.slug.clone() } else { Slug::from_name(&name) };
    let settings = Settings {
        name: name.clone(),
        slug,
        description: description(input.description.as_deref()),
        wg_port: Port(port),
        keepalive_secs: Secs(keepalive),
    };
    cx.store.update_pool(pool.id, settings).await.map_err(|e| match e {
        StoreError::Taken("slug") => invalid("name", "Another pool in this team has a name like that."),
        other => store_error(other),
    })?;
    let hub_id = hub.map(|m| m.machine.id);
    if hub_id != pool.hub_machine_id {
        cx.store.set_hub(pool.id, hub_id).await.map_err(store_error)?;
        if let Some(to) = hub {
            let from =
                pool.hub_machine_id.and_then(|id| machines.iter().find(|m| m.machine.id == id)).map(|m| m.machine.uuid);
            crate::activity::pool(
                &cx,
                pool,
                access.user.id,
                Some(ip),
                Activity::HubChanged { from, to: to.machine.uuid },
            )
            .await;
        }
    }
    if name != pool.name {
        crate::activity::pool(
            &cx,
            pool,
            access.user.id,
            Some(ip),
            Activity::PoolRenamed { from: pool.name.clone(), to: name },
        )
        .await;
    }
    Ok(Redirect::to(format!("/pools/{}/settings", pool.uuid)))
}

/// `DELETE /pools/{pool}`. Owners and admins; only once it has no machines.
pub async fn destroy(cx: Cx<App>, ip: ClientIp, access: ManagePool) -> Result<Redirect> {
    let pool = &access.pool;
    cx.store.delete_pool(pool.id, domain::time::Timestamp::now()).await.map_err(store_error)?;
    crate::activity::pool(&cx, pool, access.user.id, Some(ip), Activity::PoolDeleted).await;
    Ok(Redirect::to("/"))
}
