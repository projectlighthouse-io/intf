//! The pool's Alerts page: what you hear about (rules) and where (channels), "Send test",
//! and the messages that couldn't be delivered.

use domain::{
    alerts::{AlertKind, AlertRule, ChannelKind, RuleSettings},
    ids::AlertChannelUuid,
    store::{AlertStore, MachineStore, StoreError},
    time::{Rfc3339, Timestamp},
};
use route::{Body, Cx, IntoResponse, Json, Path, Redirect, http::Response, http::StatusCode};
use serde::{Deserialize, Serialize};
use session::Session;

use super::{accounts::flash, invalid, pools::PoolSummary, server_error};
use crate::{
    access::{ManagePool, PoolAccess},
    alerts::{
        channels::{ChannelConfig, ChannelForm, FormError},
        send,
    },
    client_ip::ClientIp,
    rate_limit::{Feature, Subject},
    state::App,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Flash key for a webhook's signing secret: shown on the next page only.
const CREATED: &str = "alert_channel.created";

/// A rule as the page lists it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "alerts.ts")]
pub struct RuleRow {
    kind: AlertKind,
    title: String,
    help: String,
    enabled: bool,
    /// For CPU, memory and disk.
    threshold_pct: Option<f64>,
    /// How long the condition must hold; `None` for kinds where it doesn't apply.
    for_secs: Option<i64>,
    channels: Vec<AlertChannelUuid>,
}

/// A channel as the page lists it. Never its settings.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "alerts.ts")]
pub struct ChannelRow {
    uuid: AlertChannelUuid,
    kind: ChannelKind,
    name: String,
    last_sent_at: Option<Rfc3339>,
    last_failed_at: Option<Rfc3339>,
    last_error: Option<String>,
}

/// A message that gave up.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "alerts.ts")]
pub struct FailureRow {
    title: String,
    channel: String,
    error: String,
    attempts: i64,
    at: Rfc3339,
}

/// A webhook channel's signing secret, right after it was made.
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "alerts.ts")]
pub struct CreatedChannel {
    name: String,
    secret: String,
}

/// Props for `pools/alerts`.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "alerts.ts")]
pub struct AlertsPage {
    pool: PoolSummary,
    can_manage: bool,
    rules: Vec<RuleRow>,
    channels: Vec<ChannelRow>,
    failures: Vec<FailureRow>,
    /// This page load only.
    created: Option<CreatedChannel>,
    /// "Test sent", or why it wasn't.
    status: Option<String>,
}

fn texts(kind: AlertKind) -> (&'static str, &'static str) {
    match kind {
        AlertKind::MachineOffline => ("Machine goes offline", "No heartbeat for"),
        AlertKind::MachineOnline => ("Machine back online", "Only after an offline alert"),
        AlertKind::HubUnreachable => ("Hub unreachable", "Home machines lose their way in. Sent at once."),
        AlertKind::FirewallFailed => {
            ("Firewall failed", "A machine couldn't apply its access rules and took its mesh down.")
        }
        AlertKind::LinkDown => ("Link down", "No handshake with the hub for"),
        AlertKind::CpuHigh => ("CPU high", "Over the threshold for"),
        AlertKind::MemoryHigh => ("Memory high", "Over the threshold for"),
        AlertKind::DiskHigh => ("Disk filling up", "Over the threshold for"),
        AlertKind::JoinFailed => ("Join failed", "A machine couldn't join"),
        AlertKind::MachineJoined => ("New machine joined", "Useful if others hold join tokens"),
        AlertKind::AgentOutdated => ("Agent outdated", "A machine runs an older agent than the panel"),
    }
}

/// Kinds whose `for_secs` the page lets you set.
fn has_duration(kind: AlertKind) -> bool {
    matches!(
        kind,
        AlertKind::MachineOffline
            | AlertKind::LinkDown
            | AlertKind::CpuHigh
            | AlertKind::MemoryHigh
            | AlertKind::DiskHigh
    )
}

async fn rules(cx: &App, pool: &domain::pools::Pool) -> Result<Vec<AlertRule>> {
    cx.store.alert_rules(pool.id, AlertKind::defaults, Timestamp::now()).await.map_err(server_error)
}

/// `GET /pools/{pool}/settings/alerts`.
pub async fn index(cx: Cx<App>, access: PoolAccess, session: Session) -> Result<inertia::Page<AlertsPage>> {
    let pool = &access.pool;
    let machines = cx.store.machines(pool.id).await.map_err(server_error)?;
    let channels = cx.store.alert_channels(pool.id).await.map_err(server_error)?;
    let uuid_of = |id| channels.iter().find(|c| c.id == id).map(|c| c.uuid);
    let rules = rules(&cx, pool)
        .await?
        .into_iter()
        .map(|r| {
            let (title, help) = texts(r.kind);
            RuleRow {
                kind: r.kind,
                title: title.into(),
                help: help.into(),
                enabled: r.enabled,
                threshold_pct: r.threshold_pct,
                for_secs: has_duration(r.kind).then_some(r.for_secs),
                channels: r.channels.iter().filter_map(|c| uuid_of(*c)).collect(),
            }
        })
        .collect();
    let failures = cx
        .store
        .failed_deliveries(pool.id, 10)
        .await
        .map_err(server_error)?
        .into_iter()
        .map(|d| FailureRow {
            channel: channels
                .iter()
                .find(|c| c.id == d.channel_id)
                .map_or_else(|| "a removed channel".into(), |c| c.name.clone()),
            title: d.title,
            error: d.last_error.unwrap_or_default(),
            attempts: d.attempts,
            at: Rfc3339(d.created_at),
        })
        .collect();
    let channels = channels
        .iter()
        .map(|c| ChannelRow {
            uuid: c.uuid,
            kind: c.kind,
            name: c.name.clone(),
            last_sent_at: c.last_sent_at.map(Rfc3339),
            last_failed_at: c.last_failed_at.map(Rfc3339),
            last_error: c.last_error.clone(),
        })
        .collect();
    Ok(inertia::render(
        "pools/alerts",
        AlertsPage {
            pool: super::pools::summary(pool, &machines),
            can_manage: access.role.manages_pools(),
            rules,
            channels,
            failures,
            created: session.get(CREATED).ok().flatten(),
            status: session.get(super::accounts::STATUS).ok().flatten(),
        },
    ))
}

fn here(pool: &domain::pools::Pool) -> String {
    format!("/pools/{}/settings/alerts", pool.uuid)
}

/// `{kind}` in the path.
#[derive(Deserialize)]
pub struct KindPath {
    kind: AlertKind,
}

/// `PATCH /pools/{pool}/alert-rules/{kind}`.
#[derive(Deserialize)]
pub struct RuleForm {
    enabled: bool,
    #[serde(default)]
    threshold_pct: Option<f64>,
    #[serde(default)]
    for_secs: Option<i64>,
    #[serde(default)]
    channels: Vec<AlertChannelUuid>,
}

/// `PATCH /pools/{pool}/alert-rules/{kind}`. Owners and admins.
pub async fn update_rule(
    cx: Cx<App>,
    access: ManagePool,
    Path(KindPath { kind }): Path<KindPath>,
    Json(form): Json<RuleForm>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let rule = rules(&cx, pool)
        .await?
        .into_iter()
        .find(|r| r.kind == kind)
        .ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
    let threshold_pct = if kind.has_threshold() {
        match form.threshold_pct {
            Some(t) if (1.0..=100.0).contains(&t) => Some(t),
            _ => return Err(invalid("threshold_pct", "Use a percentage from 1 to 100.")),
        }
    } else {
        None
    };
    let for_secs = if has_duration(kind) {
        match form.for_secs {
            Some(s) if (0..=86_400).contains(&s) => s,
            _ => return Err(invalid("for_secs", "Use up to 24 hours.")),
        }
    } else {
        rule.for_secs
    };
    let all = cx.store.alert_channels(pool.id).await.map_err(server_error)?;
    let mut channels = Vec::new();
    for uuid in &form.channels {
        let c =
            all.iter().find(|c| c.uuid == *uuid).ok_or_else(|| invalid("channels", "Pick channels of this pool."))?;
        if !channels.contains(&c.id) {
            channels.push(c.id);
        }
    }
    let settings = RuleSettings { enabled: form.enabled, threshold_pct, for_secs, channels };
    cx.store.save_alert_rule(rule.id, settings, Timestamp::now()).await.map_err(server_error)?;
    tracing::info!(?kind, enabled = form.enabled, "alert rule changed");
    Ok(Redirect::to(here(pool)))
}

/// `POST /pools/{pool}/alert-channels`.
#[derive(Deserialize)]
pub struct NewChannelForm {
    kind: ChannelKind,
    #[serde(flatten)]
    fields: ChannelForm,
}

/// `POST /pools/{pool}/alert-channels`. Owners and admins. A webhook's signing secret is
/// shown once, on the next page.
pub async fn store(
    cx: Cx<App>,
    access: ManagePool,
    session: Session,
    Json(form): Json<NewChannelForm>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let mut secret = None;
    let (config, name) = ChannelConfig::from_form(form.kind, &form.fields, || {
        let s = crate::secrets::webhook_secret().unwrap_or_default();
        secret = Some(s.clone());
        s
    })
    .map_err(|FormError(field, message)| invalid(field, message))?;
    if matches!(&config, ChannelConfig::Webhook { secret, .. } if secret.is_empty()) {
        return Err(server_error("no randomness for a webhook secret"));
    }
    let sealed = config.seal(&*cx.sealer).map_err(server_error)?;
    let new = domain::store::NewChannel {
        pool_id: pool.id,
        kind: form.kind,
        name: name.clone(),
        config: sealed,
        created_by: domain::ids::UserId(access.user.id),
    };
    let channel = cx.store.create_alert_channel(new, Timestamp::now()).await.map_err(server_error)?;
    tracing::info!(channel = %channel.uuid, kind = ?form.kind, "alert channel added");
    if let Some(secret) = secret
        && let Err(e) = session.flash(CREATED, &CreatedChannel { name, secret })
    {
        tracing::error!(error = %e, "flashing the webhook secret");
    }
    Ok(Redirect::to(here(pool)))
}

/// `{channel}` in the path.
#[derive(Deserialize)]
pub struct ChannelPath {
    channel: AlertChannelUuid,
}

async fn find(cx: &App, pool: &domain::pools::Pool, uuid: AlertChannelUuid) -> Result<domain::alerts::AlertChannel> {
    match cx.store.alert_channel(pool.id, uuid).await {
        Ok(c) => Ok(c),
        Err(StoreError::NotFound) => Err(StatusCode::NOT_FOUND.into_response()),
        Err(e) => Err(server_error(e)),
    }
}

/// `DELETE /pools/{pool}/alert-channels/{channel}`. Owners and admins.
pub async fn destroy(
    cx: Cx<App>,
    access: ManagePool,
    Path(ChannelPath { channel }): Path<ChannelPath>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let c = find(&cx, pool, channel).await?;
    cx.store.delete_alert_channel(c.id, Timestamp::now()).await.map_err(server_error)?;
    tracing::info!(channel = %c.uuid, "alert channel removed");
    Ok(Redirect::to(here(pool)))
}

/// `POST /pools/{pool}/alert-channels/{channel}/test`: send a test message now and say
/// how it went. Limited by `[rate_limits] alert_test`.
pub async fn test(
    cx: Cx<App>,
    ip: ClientIp,
    access: ManagePool,
    session: Session,
    Path(ChannelPath { channel }): Path<ChannelPath>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let who = Subject { ip: Some(ip.0), user: Some(access.user.id), ..Subject::default() };
    cx.limits.hit(Feature::AlertTest, &who).await.map_err(|e| super::limited("channel", e))?;
    let c = find(&cx, pool, channel).await?;
    let config = ChannelConfig::open(&c.config, &*cx.sealer).map_err(server_error)?;
    let link = format!("{}{}", cx.cfg.app.url.trim_end_matches('/'), here(pool));
    let id = uuid::Uuid::now_v7().to_string();
    let m = send::Message {
        title: "Test from intf",
        body: &format!("Alerts for {} will arrive here.", pool.name),
        link: Some(&link),
        event: "test",
        id: &id,
    };
    match send::send(&cx, &config, &m).await {
        Ok(()) => flash(&session, &format!("Test sent to {}.", c.name)),
        Err(e) => flash(&session, &format!("The test to {} failed: {e}", c.name)),
    }
    Ok(Redirect::to(here(pool)))
}
