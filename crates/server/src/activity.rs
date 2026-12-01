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

/// An event about a machine, by a person.
pub async fn machine_by(cx: &App, pool: &Pool, machine: MachineId, user: i64, ip: ClientIp, activity: Activity) {
    let event = NewActivity {
        team_id: pool.team_id,
        pool_id: Some(pool.id),
        machine_id: Some(machine),
        actor: Actor::User(UserId(user)),
        activity,
        ip: Some(IpAddress(ip.0)),
    };
    if let Err(e) = cx.store.record(event, Timestamp::now()).await {
        tracing::error!(error = %e, "activity log");
    }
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

/// Someone signed in. A browser they hadn't used before (and not their very first) is
/// marked in the feed and put in their own bell.
pub async fn signed_in(cx: &App, user: i64, who: &crate::client_ip::Visitor, method: domain::activity::SignInMethod) {
    let ip = who.ip;
    use domain::{
        alerts::{NewNotification, NotificationTone},
        store::NotificationStore,
    };
    let device = crate::handlers::account::describe_user_agent(who.user_agent.as_deref().unwrap_or_default());
    let now = Timestamp::now();
    let (new, first) = cx.store.remember_device(UserId(user), &device, now).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "known devices");
        (false, false)
    });
    let new_device = new && !first;
    account(cx, user, Some(ip), Activity::SignedIn { method, device: Some(device.clone()), new_device }).await;
    if new_device {
        let note = NewNotification {
            activity_event_id: None,
            title: "Signed in from a new device".into(),
            body: Some(format!("{device} from {}. Not you? Sign it out on your account page.", ip.0)),
            link: Some("/account".into()),
            tone: NotificationTone::Warn,
        };
        if let Err(e) = cx.store.notify(&[UserId(user)], note, now).await {
            tracing::error!(error = %e, "new device notification");
        }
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
