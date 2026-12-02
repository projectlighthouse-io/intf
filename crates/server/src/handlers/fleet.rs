//! Controlling one machine: maintenance windows, restarting its agent, rebooting it. All
//! for owners and admins; restart and reboot also need sudo mode and the machine's name
//! typed back.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use domain::{activity::Activity, machines::Maintenance, store::MaintenanceStore, time::Timestamp};
use serde::Deserialize;

use super::{invalid, server_error};
use crate::{access::MachineAccess, agents, client_ip::ClientIp, state::App, users::User};

use super::Result;

fn here(access: &MachineAccess) -> String {
    format!("/pools/{}/machines/{}", access.pool.pool.uuid, access.machine.uuid)
}

fn manages(access: &MachineAccess) -> Result<()> {
    if access.pool.role.manages_pools() { Ok(()) } else { Err(super::forbidden()) }
}

/// `POST …/maintenance`.
#[derive(Deserialize)]
pub struct MaintenanceForm {
    /// Ends by itself after this many minutes; `None`: until turned off.
    #[serde(default)]
    minutes: Option<u32>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    isolate: bool,
}

/// `POST /pools/{pool}/machines/{machine}/maintenance`: start a window (or change it).
/// Alerts stay quiet until it ends; isolating cuts every link but the hub's.
pub async fn start(
    cx: crate::edge::Intf,
    ip: ClientIp,
    access: MachineAccess,
    Json(f): Json<MaintenanceForm>,
) -> Result<Redirect> {
    manages(&access)?;
    let pool = &access.pool.pool;
    let m = &access.machine;
    if f.minutes.is_some_and(|n| n == 0 || n > 30 * 24 * 60) {
        return Err(invalid("minutes", "Up to 30 days, or until you end it."));
    }
    if f.isolate && pool.hub_machine_id == Some(m.id) {
        return Err(invalid("isolate", "The hub can't be isolated: every other machine goes through it."));
    }
    let note = f.note.map(|n| n.trim().chars().take(200).collect::<String>()).filter(|n| !n.is_empty());
    let now = Timestamp::now();
    let until = f.minutes.map(|n| Timestamp(now.0 + i64::from(n) * 60));
    let window = Maintenance { until, note, isolated: f.isolate };
    cx.store.set_maintenance(m.id, Some(window), now).await.map_err(server_error)?;
    tracing::info!(machine = %m.uuid, isolated = f.isolate, "maintenance started");
    let event = Activity::MaintenanceStarted { until, isolated: f.isolate };
    crate::activity::machine_by(&cx, pool, m.id, access.pool.user.id, ip, event).await;
    agents::push_pool(&cx, pool.id).await;
    Ok(super::to(here(&access)))
}

/// `DELETE /pools/{pool}/machines/{machine}/maintenance`.
pub async fn end(cx: crate::edge::Intf, ip: ClientIp, access: MachineAccess) -> Result<Redirect> {
    manages(&access)?;
    let pool = &access.pool.pool;
    let m = &access.machine;
    cx.store.set_maintenance(m.id, None, Timestamp::now()).await.map_err(server_error)?;
    tracing::info!(machine = %m.uuid, "maintenance ended");
    let event = Activity::MaintenanceEnded { expired: false };
    crate::activity::machine_by(&cx, pool, m.id, access.pool.user.id, ip, event).await;
    agents::push_pool(&cx, pool.id).await;
    Ok(super::to(here(&access)))
}

/// The machine's name, typed back.
#[derive(Deserialize)]
pub struct Confirm {
    #[serde(default)]
    confirm: String,
}

async fn act(
    cx: &App,
    ip: ClientIp,
    access: &MachineAccess,
    confirm: &str,
    msg: proto::ServerMessage,
    event: Activity,
) -> Result<Redirect> {
    manages(access)?;
    let m = &access.machine;
    if confirm.trim() != m.name.as_str() {
        return Err(invalid("confirm", format!("Type {} to confirm.", m.name)));
    }
    if !cx.agents.is_connected(m.id).await {
        return Err(invalid("confirm", "Its agent isn't connected."));
    }
    tracing::warn!(machine = %m.uuid, action = msg.kind(), "machine action");
    cx.agents.send(m.id, msg).await;
    crate::activity::machine_by(cx, &access.pool.pool, m.id, access.pool.user.id, ip, event).await;
    Ok(super::to(here(access)))
}

/// `POST …/restart-agent`. Sudo mode, name typed back.
pub async fn restart_agent(
    cx: crate::edge::Intf,
    ip: ClientIp,
    _: crate::sudo::RecentlyConfirmed,
    access: MachineAccess,
    Json(c): Json<Confirm>,
) -> Result<Redirect> {
    act(&cx, ip, &access, &c.confirm, proto::ServerMessage::RestartAgent, Activity::AgentRestartRequested).await
}

/// `POST …/reboot`. Sudo mode, name typed back.
pub async fn reboot(
    cx: crate::edge::Intf,
    ip: ClientIp,
    _: crate::sudo::RecentlyConfirmed,
    access: MachineAccess,
    Json(c): Json<Confirm>,
) -> Result<Redirect> {
    act(&cx, ip, &access, &c.confirm, proto::ServerMessage::Reboot, Activity::RebootRequested).await
}
