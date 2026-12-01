//! Alerts: the evaluator opens and closes them, each firing is queued once per channel
//! and given to the team in-app, and the delivery worker sends the queue.

pub mod channels;
pub mod deliver;
pub mod evaluate;
pub mod send;

use domain::{
    alerts::{AlertKind, AlertRule, DeliveryEvent, NewDelivery, NewNotification, NotificationTone},
    ids::{ActivityEventId, UserId},
    machines::Machine,
    pools::Pool,
    store::{AlertStore, NotificationStore, StoreResult},
    time::Timestamp,
};

use crate::state::App;

/// One side of an alert: what to say and where it points.
#[derive(Debug, Clone)]
pub struct Firing {
    /// Opened or closed.
    pub event: DeliveryEvent,
    /// One line.
    pub title: String,
    /// Details.
    pub body: String,
    /// Its dot in the bell.
    pub tone: NotificationTone,
    /// The activity event it reports, if any.
    pub activity: Option<ActivityEventId>,
}

/// The machine's page.
pub fn machine_path(pool: &Pool, machine: &Machine) -> String {
    format!("/pools/{}/machines/{}", pool.uuid, machine.uuid)
}

/// Queue `f` for every channel of `rule` and put it in every team member's bell.
pub async fn fire(app: &App, pool: &Pool, rule: &AlertRule, machine: &Machine, f: Firing) -> StoreResult<()> {
    let path = machine_path(pool, machine);
    tracing::info!(kind = ?rule.kind, machine = %machine.uuid, event = ?f.event, "alert");
    let now = Timestamp::now();
    for channel in &rule.channels {
        let new = NewDelivery {
            channel_id: *channel,
            machine_id: Some(machine.id),
            activity_event_id: f.activity,
            event: f.event,
            title: f.title.clone(),
            body: f.body.clone(),
            link: Some(format!("{}{path}", app.cfg.app.url.trim_end_matches('/'))),
        };
        app.store.enqueue_delivery(new, now).await?;
    }
    let members = match teams::Store::team_members(crate::access::teams(&app.pool).store(), pool.team_id.0).await {
        Ok(m) => m.into_iter().map(|m| UserId(m.user_id)).collect::<Vec<_>>(),
        Err(e) => {
            tracing::error!(error = %e, "team members for a notification");
            Vec::new()
        }
    };
    let note = NewNotification {
        activity_event_id: f.activity,
        title: f.title,
        body: Some(f.body).filter(|b| !b.is_empty()),
        link: Some(path),
        tone: f.tone,
    };
    app.store.notify(&members, note, now).await
}

/// Something that happened (a join, a failed join): fire `kind` once, if it's on.
pub async fn event(
    app: &App,
    pool: &Pool,
    machine: &Machine,
    kind: AlertKind,
    title: String,
    body: String,
    activity: Option<ActivityEventId>,
) {
    let result = async {
        let now = Timestamp::now();
        if machine.in_maintenance(now) {
            return Ok(());
        }
        let rules = app.store.alert_rules(pool.id, AlertKind::defaults, now).await?;
        // Events don't stay open, so they keep no alert state.
        let Some(rule) = rules.into_iter().find(|r| r.kind == kind && r.enabled) else { return Ok(()) };
        let tone = if kind == AlertKind::JoinFailed { NotificationTone::Warn } else { NotificationTone::Ink };
        let f = Firing { event: DeliveryEvent::Opened, title, body, tone, activity };
        fire(app, pool, &rule, machine, f).await
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, ?kind, "alert event");
    }
}
