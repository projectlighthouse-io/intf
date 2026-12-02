//! A pool's Updates page: the agent this panel ships, each machine's version, and rolling
//! the new one out (owners and admins, in sudo mode).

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
    activity::Activity,
    ids::MachineUuid,
    rollouts::RolloutStatus,
    store::{MachineStore, RolloutStore},
    time::Timestamp,
};
use serde::Serialize;

use super::{invalid, pools::PoolSummary, server_error};
use crate::{
    access::{ManagePool, PoolAccess},
    client_ip::ClientIp,
    releases::{self, Artifact},
    state::App,
    users::User,
};

use super::Result;

/// A machine on the Updates page.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "updates.ts")]
pub struct UpdateRow {
    uuid: MachineUuid,
    name: String,
    is_hub: bool,
    online: bool,
    /// The agent it runs, if it said.
    version: Option<String>,
    /// Its build, e.g. `linux-arm64`; `None`: none is made for it.
    target: Option<String>,
    up_to_date: bool,
    /// Its step in the rollout of this version, if it's in one.
    status: Option<RolloutStatus>,
    error: Option<String>,
}

/// Props for `pools/updates`.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "updates.ts")]
pub struct UpdatesPage {
    pool: PoolSummary,
    /// The version this panel ships.
    version: String,
    artifacts: Vec<Artifact>,
    machines: Vec<UpdateRow>,
    /// A rollout of this version is still going in the pool.
    rolling: bool,
    can_manage: bool,
}

/// `GET /pools/{pool}/updates`.
pub async fn index(cx: crate::edge::Intf, access: PoolAccess) -> Result<inertia::Page> {
    let pool = &access.pool;
    let version = releases::version();
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let steps = cx.store.rollout_steps(pool.id, version).await.map_err(server_error)?;
    let mut rows = Vec::new();
    for m in &machines {
        let facts = cx.store.facts(m.machine.id).await.map_err(server_error)?;
        let running = facts.as_ref().and_then(|f| f.agent_version.clone()).map(|v| v.0.to_string());
        let step = steps.iter().find(|s| s.machine_id == m.machine.id);
        rows.push(UpdateRow {
            uuid: m.machine.uuid,
            name: m.machine.name.to_string(),
            is_hub: pool.hub_machine_id == Some(m.machine.id),
            online: m.machine.status == domain::machines::MachineStatus::Online,
            up_to_date: running.as_deref() == Some(version),
            version: running,
            target: releases::target_of(m.machine.kind, facts.and_then(|f| f.arch)).map(str::to_owned),
            status: step.map(|s| s.status),
            error: step.and_then(|s| s.error.clone()),
        });
    }
    let rolling = steps.iter().any(|s| matches!(s.status, RolloutStatus::Pending | RolloutStatus::Updating));
    Ok(inertia::render(
        "pools/updates",
        UpdatesPage {
            pool: super::pools::summary(pool, &machines),
            version: version.to_owned(),
            artifacts: releases::artifacts(&cx),
            machines: rows,
            rolling,
            can_manage: access.role.manages_pools(),
        },
    ))
}

/// `POST /pools/{pool}/agent-rollouts`: update every machine not on this version, one at a
/// time, the hub last. Owners and admins, sudo mode.
pub async fn store(
    cx: crate::edge::Intf,
    ip: ClientIp,
    _: crate::sudo::RecentlyConfirmed,
    access: ManagePool,
) -> Result<Redirect> {
    let pool = &access.pool;
    let version = releases::version();
    if !releases::artifacts(&cx).iter().any(|a| a.signed) {
        return Err(invalid(
            "version",
            "No agent build shipped with this panel is signed. Sign them with scripts/sign-agents.sh.",
        ));
    }
    let mut machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    machines.sort_by_key(|m| (pool.hub_machine_id == Some(m.machine.id), m.machine.name.to_string()));
    let mut outdated = Vec::new();
    for m in &machines {
        let running = cx
            .store
            .facts(m.machine.id)
            .await
            .map_err(server_error)?
            .and_then(|f| f.agent_version)
            .map(|v| v.0.to_string());
        if running.as_deref() != Some(version) {
            outdated.push(m.machine.id);
        }
    }
    if outdated.is_empty() {
        return Err(invalid("version", "Every machine already runs this version."));
    }
    let user = access.user.id;
    let added = cx
        .store
        .start_rollout(version, &outdated, domain::ids::UserId(user), Timestamp::now())
        .await
        .map_err(server_error)?;
    tracing::info!(version, machines = added, "rollout started");
    let event = Activity::RolloutStarted { version: version.to_owned(), machines: usize::try_from(added).unwrap_or(0) };
    crate::activity::pool(&cx, pool, user, Some(ip), event).await;
    Ok(super::to(format!("/pools/{}/updates", pool.uuid)))
}
