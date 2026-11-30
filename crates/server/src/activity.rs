//! Writing to the activity log from handlers. A failed write is logged, never shown:
//! the action itself already happened.

use domain::{
    activity::{Activity, Actor, NewActivity},
    ids::{TeamId, UserId},
    store::ActivityStore,
    time::Timestamp,
    types::IpAddress,
};

use crate::{client_ip::ClientIp, state::App};

/// An event in `team`'s log, by `user`.
pub async fn record(cx: &App, team: i64, user: i64, ip: Option<ClientIp>, activity: Activity) {
    let event = NewActivity {
        team_id: TeamId(team),
        pool_id: None,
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
    let team: Result<Option<i64>, _> =
        sqlx::query_scalar("select current_team_id from users where id = ?").bind(user).fetch_one(cx.db.pool()).await;
    match team {
        Ok(Some(team)) => record(cx, team, user, ip, activity).await,
        Ok(None) => {}
        Err(e) => tracing::error!(error = %e, "activity log: current team"),
    }
}
