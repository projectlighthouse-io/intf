//! Writing to the activity log from handlers. A failed write is logged, never shown:
//! the action itself already happened.

use domain::{
    activity::{Activity, Actor, NewActivity},
    ids::{MachineId, PoolId, TeamId, UserId},
    pools::Pool,
    store::ActivityStore,
    time::Timestamp,
    types::IpAddress,
};

use crate::{client_ip::ClientIp, state::App};

/// An event in `team`'s log, by `user`.
pub async fn record(cx: &App, team: i64, user: i64, ip: Option<ClientIp>, activity: Activity) {
    write(cx, TeamId(team), None, user, ip, activity).await;
}

/// An event about a pool, in its team's log.
pub async fn pool(cx: &App, pool: &Pool, user: i64, ip: Option<ClientIp>, activity: Activity) {
    write(cx, pool.team_id, Some(pool.id), user, ip, activity).await;
}

/// An event about a machine, by its agent or by the control plane itself. Returns its id,
/// for alerts that report it.
pub async fn machine(
    cx: &App,
    pool: &Pool,
    machine: MachineId,
    actor: Actor,
    activity: Activity,
) -> Option<domain::ids::ActivityEventId> {
    let event = NewActivity {
        team_id: pool.team_id,
        pool_id: Some(pool.id),
        machine_id: Some(machine),
        actor,
        activity,
        ip: None,
    };
    match cx.store.record(event, Timestamp::now()).await {
        Ok(e) => Some(e.id),
        Err(e) => {
            tracing::error!(error = %e, "activity log");
            None
        }
    }
}

async fn write(cx: &App, team: TeamId, pool: Option<PoolId>, user: i64, ip: Option<ClientIp>, activity: Activity) {
    let event = NewActivity {
        team_id: team,
        pool_id: pool,
        machine_id: None,
        actor: Actor::User(UserId(user)),
        activity,
        ip: ip.map(|ip| IpAddress(ip.0)),
    };
    if let Err(e) = cx.store.record(event, Timestamp::now()).await {
        tracing::error!(error = %e, "activity log");
    }
}

/// An account event (sign-in, password, two-factor, ...) in the log of the user's current
/// team. Skipped while they have none: there's no log to put it in yet.
pub async fn account(cx: &App, user: i64, ip: Option<ClientIp>, activity: Activity) {
    use domain::store::TeamStore;
    match cx.store.current_team(domain::ids::UserId(user)).await {
        Ok(Some(team)) => record(cx, team.0, user, ip, activity).await,
        Ok(None) => {}
        Err(e) => tracing::error!(error = %e, "activity log: current team"),
    }
}
