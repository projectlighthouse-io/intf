//! `agent_rollouts`: one row per machine in a rollout of an agent version.

use domain::{
    ids::{MachineId, UserId},
    rollouts::{RolloutStatus, RolloutStep},
    time::Timestamp,
};
use laravel::model::model;

/// One machine's step in rolling out `version`.
///
/// The table's key is `(version, machine_id)`, and a model has one key: `version` stands in
/// for it. Never find, update or delete an `AgentRollout` by key; filter by both columns.
#[model(table = "agent_rollouts")]
pub(crate) struct AgentRollout {
    #[key]
    pub version: String,
    #[serde(skip)]
    pub machine_id: MachineId,
    pub status: RolloutStatus,
    pub position: i64,
    #[serde(skip)]
    pub started_at: Option<Timestamp>,
    #[serde(skip)]
    pub finished_at: Option<Timestamp>,
    pub error: Option<String>,
    #[serde(skip)]
    pub created_by: UserId,
    pub created_at: laravel::time::Timestamp,
}

impl From<AgentRollout> for RolloutStep {
    fn from(r: AgentRollout) -> Self {
        Self {
            version: r.version,
            machine_id: r.machine_id,
            status: r.status,
            position: r.position,
            started_at: r.started_at,
            finished_at: r.finished_at,
            error: r.error,
        }
    }
}
