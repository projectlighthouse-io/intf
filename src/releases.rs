//! The agent release this panel ships: the binaries under `public/agent/<target>/` (embedded
//! in the panel, or on disk in development), each with its `.sha256` and the `.sig` made
//! offline with the release key (`scripts/sign-agents.sh`). Its version is the panel's.
//! A target without a signature can't be rolled out.

use domain::{
    machines::{Arch, MachineKind},
    rollouts::RolloutStatus,
    store::{AgentConnectionStore, MachineStore, PoolStore, RolloutStore, StoreResult},
    time::Timestamp,
};
use serde::Serialize;

use crate::{lease::Lease, state::App};

/// The agent builds a release can carry.
pub const TARGETS: [&str; 3] = ["linux-amd64", "linux-arm64", "darwin-arm64"];

/// A machine has this long to come back on the new version (the agent itself rolls back
/// after 60 s; this leaves room for its restart).
pub const COME_BACK_WITHIN: i64 = 90;

/// The release's version: the panel's own.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// One target's build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[ts(export, export_to = "updates.ts")]
pub struct Artifact {
    /// e.g. `linux-arm64`.
    pub target: String,
    /// Built and shipped with the panel.
    pub present: bool,
    /// Signed with the release key.
    pub signed: bool,
}

/// A file under `public/`: embedded first, then on disk.
fn public_file(app: &App, path: &str) -> Option<Vec<u8>> {
    crate::embedded::file(path)
        .map(<[u8]>::to_vec)
        .or_else(|| std::fs::read(app.cfg.server.root.join("public").join(path)).ok())
}

fn text(app: &App, path: &str) -> Option<String> {
    public_file(app, path)
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// What ships for each target.
pub fn artifacts(app: &App) -> Vec<Artifact> {
    TARGETS
        .iter()
        .map(|t| Artifact {
            target: (*t).to_owned(),
            present: text(app, &format!("agent/{t}/intf-agent.sha256")).is_some(),
            signed: text(app, &format!("agent/{t}/intf-agent.sig")).is_some(),
        })
        .collect()
}

/// The build a machine runs: Macs are Apple silicon; Linux by its CPU. `None`: not one we
/// build (e.g. 32-bit ARM).
pub fn target_of(kind: MachineKind, arch: Option<Arch>) -> Option<&'static str> {
    match (kind, arch) {
        (MachineKind::Mac, _) => Some("darwin-arm64"),
        (_, Some(Arch::X86_64)) => Some("linux-amd64"),
        (_, Some(Arch::Aarch64)) => Some("linux-arm64"),
        _ => None,
    }
}

/// The offer for `target`.
///
/// # Errors
/// No signed build for it.
pub fn offer(app: &App, target: &str) -> Result<proto::UpdateOffer, String> {
    let sha256 = text(app, &format!("agent/{target}/intf-agent.sha256"))
        .ok_or_else(|| format!("no {target} build ships with this panel"))?;
    let signature = text(app, &format!("agent/{target}/intf-agent.sig"))
        .ok_or_else(|| format!("the {target} build isn't signed"))?;
    Ok(proto::UpdateOffer {
        version: version().to_owned(),
        path: format!("/agent/{target}/intf-agent"),
        sha256,
        signature,
    })
}

/// Run forever under the `rollouts` lease. Spawned by `serve`.
pub async fn run(app: App) {
    let mut every = tokio::time::interval(app.cfg.agents.check_every);
    loop {
        every.tick().await;
        let _held = match app.lease.try_acquire("rollouts").await {
            Ok(Some(held)) => held,
            Ok(None) => continue,
            Err(e) => {
                tracing::error!(error = %e, "rollouts lease");
                continue;
            }
        };
        if let Err(e) = tick(&app, Timestamp::now()).await {
            tracing::error!(error = %e, "rollouts");
        }
    }
}

/// One pass: finish or fail the machine updating, or start the next one. One machine at a
/// time per version, in order. Public for tests.
pub async fn tick(app: &App, now: Timestamp) -> StoreResult<()> {
    let steps = app.store.active_rollout_steps().await?;
    let mut versions: Vec<&str> = steps.iter().map(|s| s.version.as_str()).collect();
    versions.dedup();
    for version in versions {
        let mine: Vec<_> = steps.iter().filter(|s| s.version == version).collect();
        if let Some(step) = mine.iter().find(|s| s.status == RolloutStatus::Updating) {
            let Some((pool, machine)) = machine(app, step.machine_id).await? else {
                app.store
                    .move_rollout_step(
                        version,
                        step.machine_id,
                        RolloutStatus::Updating,
                        RolloutStatus::Failed,
                        Some("removed"),
                        now,
                    )
                    .await?;
                continue;
            };
            let running = app.store.facts(machine.id).await?.and_then(|f| f.agent_version).map(|v| v.0.to_string());
            if running.as_deref() == Some(version) && app.store.is_connected(machine.id).await? {
                if app
                    .store
                    .move_rollout_step(version, machine.id, RolloutStatus::Updating, RolloutStatus::Done, None, now)
                    .await?
                {
                    tracing::info!(machine = %machine.uuid, version, "agent updated");
                    let event = domain::activity::Activity::AgentUpdated { version: version.to_owned() };
                    crate::activity::machine(app, &pool, machine.id, domain::activity::Actor::Agent(machine.id), event)
                        .await;
                }
            } else if step.started_at.is_some_and(|t| now.0 - t.0 >= COME_BACK_WITHIN) {
                let why = format!("didn't come back on {version} within {COME_BACK_WITHIN} s");
                app.store
                    .move_rollout_step(
                        version,
                        machine.id,
                        RolloutStatus::Updating,
                        RolloutStatus::RolledBack,
                        Some(&why),
                        now,
                    )
                    .await?;
                app.store.stop_rollout(version, &format!("stopped: {} {why}", machine.name), now).await?;
                tracing::warn!(machine = %machine.uuid, version, "rollout stopped");
            }
            continue;
        }
        let Some(step) = mine.iter().find(|s| s.status == RolloutStatus::Pending) else { continue };
        let fail = |why: String| async move {
            app.store
                .move_rollout_step(
                    version,
                    step.machine_id,
                    RolloutStatus::Pending,
                    RolloutStatus::Failed,
                    Some(&why),
                    now,
                )
                .await
        };
        let Some((_, machine)) = machine(app, step.machine_id).await? else {
            fail("removed".into()).await?;
            continue;
        };
        if !app.store.is_connected(machine.id).await? {
            fail("offline".into()).await?;
            continue;
        }
        let arch = app.store.facts(machine.id).await?.and_then(|f| f.arch);
        let offer =
            target_of(machine.kind, arch).ok_or_else(|| "no build for its CPU".to_owned()).and_then(|t| offer(app, t));
        match offer {
            Err(why) => {
                fail(why).await?;
            }
            Ok(offer) => {
                if app
                    .store
                    .move_rollout_step(version, machine.id, RolloutStatus::Pending, RolloutStatus::Updating, None, now)
                    .await?
                {
                    tracing::info!(machine = %machine.uuid, version, "updating agent");
                    app.agents.send(machine.id, proto::ServerMessage::Update(offer)).await;
                }
            }
        }
    }
    Ok(())
}

/// A live machine by id, with its pool.
async fn machine(
    app: &App,
    id: domain::ids::MachineId,
) -> StoreResult<Option<(domain::pools::Pool, domain::machines::Machine)>> {
    let Some(pool_id) = app.store.pool_of(id).await? else { return Ok(None) };
    let Some(pool) = app.store.pool_by_id(pool_id).await? else { return Ok(None) };
    let found = app.store.machines(pool.id).await?.into_iter().find(|m| m.machine.id == id).map(|m| m.machine);
    Ok(found.map(|m| (pool, m)))
}

/// The agent couldn't install `version`: fail its step and stop the rollout.
pub async fn refused(app: &App, machine: &domain::machines::Machine, version: &str, error: &str) {
    let now = Timestamp::now();
    let result = async {
        let error: String = error.chars().take(300).collect();
        if app
            .store
            .move_rollout_step(version, machine.id, RolloutStatus::Updating, RolloutStatus::Failed, Some(&error), now)
            .await?
        {
            app.store.stop_rollout(version, &format!("stopped: {} refused the update", machine.name), now).await?;
        }
        Ok::<_, domain::store::StoreError>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, "recording a refused update");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_by_kind_and_cpu() {
        assert_eq!(target_of(MachineKind::Mac, None), Some("darwin-arm64"));
        assert_eq!(target_of(MachineKind::RaspberryPi, Some(Arch::Aarch64)), Some("linux-arm64"));
        assert_eq!(target_of(MachineKind::Linux, Some(Arch::X86_64)), Some("linux-amd64"));
        assert_eq!(target_of(MachineKind::RaspberryPi, Some(Arch::Armv7)), None);
    }
}
