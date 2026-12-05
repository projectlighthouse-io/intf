//! A background job: machines that stopped beating go offline; joins that never saw a
//! handshake fail.

use domain::{
    activity::{Activity, Actor},
    join::{JoinError, JoinErrorKind, JoinStep, StepStatus},
    machines::MachineStatus,
    store::{
        AgentConnectionStore, JoinAttemptStore, LogStore, MachineStore, MaintenanceStore, MetricsStore, PingStore,
        PoolStore, StoreError, TerminalStore,
    },
    time::Timestamp,
    types::{Endpoint, Secs},
};

use std::time::Duration;

use domain::mesh::RollupSize;

use crate::{lease::Lease, state::App};

/// Seconds a ping may run past its last packet before it ends with every packet lost
/// (the agent dropped, or moved to another instance mid-deploy).
const PING_GRACE: i64 = 5;

/// Minute rollups are kept this long.
const MINUTES_KEPT: Duration = Duration::from_secs(14 * 86_400);

/// Hour rollups are kept this long.
const HOURS_KEPT: Duration = Duration::from_secs(365 * 86_400);

/// Sum recent samples into minutes and minutes into hours (the current, unfinished ones
/// too, so charts reach now), then drop what is past its retention.
// ponytail: recomputes the last 10 minutes and 2 hours on every pass, for every machine.
// Cheap at homelab sizes; track a high-water mark if fleets grow to thousands.
async fn roll_up(app: &App, now: Timestamp, raw_kept: Duration) -> Result<(), StoreError> {
    let minute = now.0 - now.0.rem_euclid(60);
    let hour = now.0 - now.0.rem_euclid(3600);
    app.store.roll_up(RollupSize::Minute, Timestamp(minute - 600), Timestamp(minute + 60)).await?;
    app.store.roll_up(RollupSize::Hour, Timestamp(hour - 3600), Timestamp(hour + 3600)).await?;
    let pruned = app.store.prune_metrics(now.minus(raw_kept)).await?
        + app.store.prune_rollups(RollupSize::Minute, now.minus(MINUTES_KEPT)).await?
        + app.store.prune_rollups(RollupSize::Hour, now.minus(HOURS_KEPT)).await?;
    if pruned > 0 {
        tracing::debug!(rows = pruned, "pruned old metrics");
    }
    // Logs: each pool keeps them for its own number of days.
    for pool in app.store.live_pools().await? {
        let days = u64::try_from(pool.log_retention_days).unwrap_or(7);
        let lines = app.store.prune_logs(pool.id, now.minus(Duration::from_secs(days * 86_400))).await?;
        if lines > 0 {
            tracing::debug!(pool = pool.id.0, lines, "pruned old log lines");
        }
    }
    Ok(())
}

/// Run forever. Spawned by `serve`.
pub async fn run(app: App) {
    let started = Timestamp::now();
    // ponytail: one instance, so every open terminal and connection is this process's
    // leftover. Several instances would close only rows of instances that stopped beating.
    if let Err(e) = app.store.close_all_terminals(Timestamp::now()).await {
        tracing::error!(error = %e, "closing old terminals");
    }
    match app.store.close_all_connections(Timestamp::now()).await {
        Ok(0) => {}
        Ok(n) => tracing::info!(connections = n, "closed connections left by the previous run"),
        Err(e) => tracing::error!(error = %e, "closing old connections"),
    }
    let mut every = tokio::time::interval(app.cfg.agents.check_every);
    loop {
        every.tick().await;
        // Held for this pass only; another instance may run the next one.
        let _held = match app.lease.try_acquire("agent_watch").await {
            Ok(Some(held)) => held,
            Ok(None) => continue,
            Err(e) => {
                tracing::error!(error = %e, "agent watch lease");
                continue;
            }
        };
        if let Err(e) = tick(&app, Timestamp::now(), started).await {
            tracing::error!(error = %e, "agent watch");
        }
    }
}

/// One pass. `started`: when this panel started. Nobody could heartbeat while it was down,
/// so silence only counts from then: right after a restart, agents get a full
/// `offline_after` (and joins a full `handshake_timeout`) to reconnect. Public for tests.
pub async fn tick(app: &App, now: Timestamp, started: Timestamp) -> Result<(), StoreError> {
    let cfg = &app.cfg.agents;
    roll_up(app, now, cfg.metrics_retention).await?;
    for (machine, pool) in app.store.end_expired_maintenance(now).await? {
        let Some(pool) = app.store.pool_by_id(pool).await? else { continue };
        tracing::info!(machine = machine.0, "maintenance over");
        let ended = Activity::MaintenanceEnded { expired: true };
        crate::activity::machine(app, &pool, machine, Actor::System, ended).await;
        // An isolated machine gets its links back.
        crate::agents::push_pool(app, pool.id).await;
    }
    for run in app.store.unanswered_pings(now, PING_GRACE).await? {
        let lost = vec![None; usize::try_from(run.sent).unwrap_or(0)];
        if app.store.finish_ping(run.id, None, &lost).await?.is_some() {
            tracing::warn!(run = run.id.0, "ping got no answer from the agent");
        }
    }

    let stale = now.minus(cfg.offline_after);
    let gone = if stale.0 >= started.0 { app.store.mark_stale_offline(stale).await? } else { Vec::new() };
    for (machine, pool) in gone {
        let Some(pool) = app.store.pool_by_id(pool).await? else { continue };
        let last = app
            .store
            .machines(pool.id)
            .await?
            .into_iter()
            .find(|m| m.machine.id == machine)
            .and_then(|m| m.presence.last_handshake_at);
        tracing::info!(machine = machine.0, "machine offline");
        crate::activity::machine(
            app,
            &pool,
            machine,
            Actor::System,
            Activity::MachineOffline { last_handshake_at: last },
        )
        .await;
    }

    let stalled_before = now.minus(cfg.handshake_timeout);
    let stalled =
        if stalled_before.0 >= started.0 { app.store.stalled_attempts(stalled_before).await? } else { Vec::new() };
    for attempt in stalled {
        let Some(machine_id) = attempt.machine_id else { continue };
        let Some(pool_id) = app.store.pool_of(machine_id).await? else { continue };
        let Some(pool) = app.store.pool_by_id(pool_id).await? else { continue };
        let all = app.store.machines(pool.id).await?;
        let hub = pool.hub_machine_id.and_then(|id| all.iter().find(|m| m.machine.id == id));
        let hub_endpoint =
            hub.and_then(|h| h.presence.public_ip).map(|ip| Endpoint(std::net::SocketAddr::new(ip.0, pool.wg_port.0)));
        let after = Secs(u32::try_from(cfg.handshake_timeout.as_secs()).unwrap_or(u32::MAX));
        let kind = match hub_endpoint {
            Some(hub_endpoint) => JoinErrorKind::HandshakeTimeout { after, hub_endpoint },
            None => JoinErrorKind::TimedOut { after },
        };
        let mut steps = attempt.steps.0.clone();
        if let Some(last) = steps.last_mut() {
            last.status = StepStatus::Failed;
            last.finished_at = Some(now);
        }
        let error = JoinError { step: JoinStep::Handshake, at: now, kind: kind.clone() };
        // Claimed: another instance (rolling deploy) may be failing the same attempt.
        if !app.store.fail_attempt(attempt.id, &steps, &error).await? {
            continue;
        }
        app.store.set_status(machine_id, MachineStatus::JoinFailed, now).await?;
        let failed = Activity::MachineJoinFailed { attempt: attempt.uuid, code: kind.code() };
        let event = crate::activity::machine(app, &pool, machine_id, Actor::System, failed).await;
        if let Some(m) = all.iter().find(|m| m.machine.id == machine_id) {
            let title = format!("{} couldn't join {}", m.machine.name, pool.name);
            let body = match &kind {
                JoinErrorKind::HandshakeTimeout { hub_endpoint, .. } => {
                    format!("No WireGuard handshake with the hub at {}: UDP may be blocked.", hub_endpoint.0)
                }
                _ => "It never reached the hub.".to_owned(),
            };
            crate::alerts::event(app, &pool, &m.machine, domain::alerts::AlertKind::JoinFailed, title, body, event)
                .await;
        }
    }
    Ok(())
}
