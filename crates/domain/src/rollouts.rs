//! Agent rollouts: moving every machine to the agent shipped with the panel, one at a time.

use serde::{Deserialize, Serialize};

use crate::{ids::MachineId, time::Timestamp};

/// Where one machine's update stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "updates.ts")]
pub enum RolloutStatus {
    /// Waiting for its turn.
    Pending,
    /// Told to update; waiting for it to come back on the new version.
    Updating,
    /// Running the new version.
    Done,
    /// Didn't come back on the new version in time: it went back to the old one.
    RolledBack,
    /// Couldn't start (offline, refused, no build for it), or stopped after another failed.
    Failed,
}

/// One machine in a rollout.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RolloutStep {
    /// The version being rolled out.
    pub version: String,
    /// The machine.
    pub machine_id: MachineId,
    /// Where it stands.
    pub status: RolloutStatus,
    /// Its turn; the hub's is last.
    pub position: i64,
    /// Told to update.
    pub started_at: Option<Timestamp>,
    /// Done or failed.
    pub finished_at: Option<Timestamp>,
    /// Why it failed.
    pub error: Option<String>,
}
