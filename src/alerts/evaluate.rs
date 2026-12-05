//! The alert evaluator: on every pass, for each pool, rule and machine, open the alerts
//! whose condition holds and close the ones whose condition ended. Opening and closing are
//! claimed in the store, so each fires once even if two instances evaluate at once.

use std::time::Duration;

use domain::{
    access::FirewallState,
    alerts::{AlertKind, AlertRule, DeliveryEvent, NotificationTone},
    ids::{ActivityEventId, AlertRuleId, MachineId},
    machines::{MachineStatus, MachineWithPresence},
    pools::Pool,
    store::{AccessStore, ActivityStore, AlertStore, MachineStore, MetricsStore, PoolStore, StoreResult},
    time::Timestamp,
};

use super::Firing;
use crate::{lease::Lease, state::App};

/// Samples may start this much after the window opens and still count as covering it
/// (agents report every few seconds, not exactly on the boundary).
const SLACK: i64 = 30;

/// Run forever under the `alerts` lease. Spawned by `serve`.
pub async fn run(app: App) {
    let mut every = tokio::time::interval(app.cfg.agents.check_every);
    loop {
        every.tick().await;
        let _held = match app.lease.try_acquire("alerts").await {
            Ok(Some(held)) => held,
            Ok(None) => continue,
            Err(e) => {
                tracing::error!(error = %e, "alerts lease");
                continue;
            }
        };
        if let Err(e) = tick(&app, Timestamp::now()).await {
            tracing::error!(error = %e, "alert evaluation");
        }
    }
}

/// One pass over every pool. Public for tests.
pub async fn tick(app: &App, now: Timestamp) -> StoreResult<()> {
    for pool in app.store.live_pools().await? {
        evaluate_pool(app, &pool, now).await?;
    }
    Ok(())
}

fn mins(secs: i64) -> String {
    match secs {
        s if s < 90 => format!("{s} s"),
        s => format!("{} min", (s + 30) / 60),
    }
}

/// What a holding condition says, for the message.
struct Holds {
    body: String,
}

async fn evaluate_pool(app: &App, pool: &Pool, now: Timestamp) -> StoreResult<()> {
    let rules = app.store.alert_rules(pool.id, AlertKind::defaults, now).await?;
    let machines = app.store.machines(pool.id).await?;
    let open = app.store.open_alerts(pool.id).await?;
    let firewalls = app.store.firewall_states(pool.id).await?;
    let online_rule = rules.iter().find(|r| r.kind == AlertKind::MachineOnline);
    for rule in rules.iter().filter(|r| !r.kind.is_event() && r.kind != AlertKind::MachineOnline) {
        for m in &machines {
            // Maintenance silences everything: nothing opens, nothing closes, until it's over.
            if m.machine.in_maintenance(now) {
                continue;
            }
            let opened = open.iter().find(|(r, id, _)| *r == rule.id && *id == m.machine.id).map(|(.., at)| *at);
            let holds = if rule.enabled { condition(app, pool, rule, m, &firewalls, now).await? } else { None };
            match (holds, opened) {
                (Some(h), None) if app.store.open_alert(rule.id, m.machine.id, now).await? => {
                    let activity = linked_event(app, rule.kind, m.machine.id, DeliveryEvent::Opened).await;
                    let f = opened_firing(rule.kind, pool, m, h, activity);
                    super::fire(app, pool, rule, &m.machine, f).await?;
                }
                (None, Some(since)) => {
                    if !app.store.close_alert(rule.id, m.machine.id, now).await? || !rule.enabled {
                        continue;
                    }
                    let activity = linked_event(app, rule.kind, m.machine.id, DeliveryEvent::Closed).await;
                    let f = closed_firing(rule.kind, m, now.0 - since.0, activity);
                    // "Back online" has its own switch and channels.
                    let sender = if rule.kind == AlertKind::MachineOffline {
                        online_rule.filter(|r| r.enabled)
                    } else {
                        Some(rule)
                    };
                    if let Some(sender) = sender {
                        super::fire(app, pool, sender, &m.machine, f).await?;
                    }
                }
                _ => {}
            }
        }
    }
    close_removed(app, &open, &machines, now).await
}

/// Alerts of machines that left the pool end quietly.
async fn close_removed(
    app: &App,
    open: &[(AlertRuleId, MachineId, Timestamp)],
    machines: &[MachineWithPresence],
    now: Timestamp,
) -> StoreResult<()> {
    for (rule, machine, _) in open {
        if !machines.iter().any(|m| m.machine.id == *machine) {
            app.store.close_alert(*rule, *machine, now).await?;
        }
    }
    Ok(())
}

/// The machine's own event this alert reports, so the feed can say where it was sent.
async fn linked_event(app: &App, kind: AlertKind, machine: MachineId, event: DeliveryEvent) -> Option<ActivityEventId> {
    let action = match (kind, event) {
        (AlertKind::MachineOffline | AlertKind::HubUnreachable, DeliveryEvent::Opened) => "machine.offline",
        (AlertKind::MachineOffline | AlertKind::HubUnreachable, DeliveryEvent::Closed) => "machine.online",
        _ => return None,
    };
    app.store.latest_machine_event(machine, action).await.ok().flatten()
}

/// Whether `rule`'s condition holds for `m` right now.
async fn condition(
    app: &App,
    pool: &Pool,
    rule: &AlertRule,
    m: &MachineWithPresence,
    firewalls: &[FirewallState],
    now: Timestamp,
) -> StoreResult<Option<Holds>> {
    let held_for = |since: Option<Timestamp>| since.is_some_and(|t| now.0 - t.0 >= rule.for_secs);
    let is_hub = pool.hub_machine_id == Some(m.machine.id);
    let offline = m.machine.status == MachineStatus::Offline;
    Ok(match rule.kind {
        AlertKind::MachineOffline if offline && held_for(m.presence.offline_since) => {
            let silent = m.presence.offline_since.map_or(0, |t| now.0 - t.0);
            Some(Holds { body: format!("No heartbeat for {}.", mins(silent)) })
        }
        AlertKind::HubUnreachable if is_hub && offline && held_for(m.presence.offline_since) => {
            Some(Holds { body: "Machines behind NAT can't reach the rest of the mesh until it's back.".into() })
        }
        AlertKind::LinkDown if !is_hub && m.machine.status == MachineStatus::Online => {
            let stale = m.presence.last_handshake_at.is_none_or(|t| now.0 - t.0 >= rule.for_secs);
            let joined_long_ago = m.machine.joined_at.is_some_and(|t| now.0 - t.0 >= rule.for_secs);
            (stale && joined_long_ago).then(|| Holds {
                body: format!("No WireGuard handshake with the hub for {} or more.", mins(rule.for_secs)),
            })
        }
        AlertKind::FirewallFailed => firewalls
            .iter()
            .find(|f| f.machine_id == m.machine.id)
            .and_then(|f| f.error.clone())
            .map(|e| Holds { body: format!("Its mesh is down until the rules apply: {e}") }),
        AlertKind::CpuHigh | AlertKind::MemoryHigh | AlertKind::DiskHigh
            if m.machine.status == MachineStatus::Online =>
        {
            high(app, rule, m, now).await?
        }
        AlertKind::AgentOutdated => {
            let Ok(panel) = env!("CARGO_PKG_VERSION").parse::<domain::types::AgentVersion>() else { return Ok(None) };
            app.store
                .facts(m.machine.id)
                .await?
                .and_then(|f| f.agent_version)
                .filter(|v| *v < panel)
                .map(|v| Holds { body: format!("Agent {} on a panel at {}.", v.0, panel.0) })
        }
        _ => None,
    })
}

/// Every sample over the last `for_secs` is above the threshold, and they cover the window.
async fn high(app: &App, rule: &AlertRule, m: &MachineWithPresence, now: Timestamp) -> StoreResult<Option<Holds>> {
    let Some(threshold) = rule.threshold_pct else { return Ok(None) };
    let window = rule.for_secs.max(1);
    let since = now.minus(Duration::from_secs(u64::try_from(window).unwrap_or(0)));
    let samples = app.store.metrics(m.machine.id, since).await?;
    let covered = samples.first().is_some_and(|s| s.recorded_at.0 <= since.0 + SLACK);
    if !covered {
        return Ok(None);
    }
    let facts = app.store.facts(m.machine.id).await?;
    let pct = |used: Option<domain::types::Bytes>, total: Option<domain::types::Bytes>| match (used, total) {
        #[allow(clippy::cast_precision_loss)] // byte counts far below 2^52
        (Some(u), Some(t)) if t.0 > 0 => Some(u.0 as f64 * 100.0 / t.0 as f64),
        _ => None,
    };
    let values: Option<Vec<f64>> = samples
        .iter()
        .map(|s| match rule.kind {
            AlertKind::CpuHigh => s.cpu_pct,
            AlertKind::MemoryHigh => pct(s.mem_used_bytes, facts.as_ref().and_then(|f| f.memory_bytes)),
            _ => pct(s.disk_used_bytes, facts.as_ref().and_then(|f| f.disk_bytes)),
        })
        .collect();
    let Some(values) = values else { return Ok(None) };
    if values.is_empty() || values.iter().any(|v| *v <= threshold) {
        return Ok(None);
    }
    let what = match rule.kind {
        AlertKind::CpuHigh => "CPU",
        AlertKind::MemoryHigh => "Memory",
        _ => "Disk",
    };
    let last = values.last().copied().unwrap_or_default();
    Ok(Some(Holds { body: format!("{what} at {last:.0}%, over {threshold:.0}% for {}.", mins(window)) }))
}

fn opened_firing(
    kind: AlertKind,
    pool: &Pool,
    m: &MachineWithPresence,
    h: Holds,
    activity: Option<ActivityEventId>,
) -> Firing {
    let name = m.machine.name.as_str();
    let (title, tone) = match kind {
        AlertKind::MachineOffline => (format!("{name} went offline"), NotificationTone::Warn),
        AlertKind::HubUnreachable => (format!("Hub {name} is unreachable"), NotificationTone::Danger),
        AlertKind::LinkDown => (format!("{name} lost its link to the hub"), NotificationTone::Warn),
        AlertKind::FirewallFailed => (format!("{name} couldn't apply its access rules"), NotificationTone::Danger),
        AlertKind::CpuHigh => (format!("{name}: CPU high"), NotificationTone::Warn),
        AlertKind::MemoryHigh => (format!("{name}: memory high"), NotificationTone::Warn),
        AlertKind::DiskHigh => (format!("{name}: disk filling up"), NotificationTone::Warn),
        AlertKind::AgentOutdated => (format!("{name} runs an older agent"), NotificationTone::Ink),
        _ => (format!("{name} in {}", pool.name), NotificationTone::Ink),
    };
    Firing { event: DeliveryEvent::Opened, title, body: h.body, tone, activity }
}

fn closed_firing(kind: AlertKind, m: &MachineWithPresence, lasted: i64, activity: Option<ActivityEventId>) -> Firing {
    let name = m.machine.name.as_str();
    let title = match kind {
        AlertKind::MachineOffline => format!("{name} is back online"),
        AlertKind::HubUnreachable => format!("Hub {name} is reachable again"),
        AlertKind::LinkDown => format!("{name}'s link to the hub is back"),
        AlertKind::FirewallFailed => format!("{name} applies its access rules again"),
        AlertKind::CpuHigh => format!("{name}: CPU back to normal"),
        AlertKind::MemoryHigh => format!("{name}: memory back to normal"),
        AlertKind::DiskHigh => format!("{name}: disk back under the threshold"),
        AlertKind::AgentOutdated => format!("{name}'s agent is up to date"),
        _ => format!("{name}: resolved"),
    };
    Firing {
        event: DeliveryEvent::Closed,
        title,
        body: format!("After {}.", mins(lasted)),
        tone: NotificationTone::Ok,
        activity,
    }
}
