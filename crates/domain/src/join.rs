//! Join tokens and join attempts: how a machine gets into a pool.

use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use crate::{
    ids::{JoinAttemptId, JoinAttemptUuid, JoinTokenId, JoinTokenUuid, MachineId, PoolId, UserId},
    time::Timestamp,
    types::{AgentVersion, Cidr, Endpoint, IpAddress, Label, MachineName, Secs, TokenHash, TokenPrefix},
};

/// Single machine or many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum JoinTokenKind {
    /// One machine, then used up. The default from "Add machine".
    SingleUse,
    /// Many machines until `max_uses`, expiry or revoke. For cloud-init, Ansible, images.
    Reusable,
}

/// A join token. The secret itself is shown once; only its hash is kept.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct JoinToken {
    /// Internal id.
    pub id: JoinTokenId,
    /// Public id.
    pub uuid: JoinTokenUuid,
    /// Pool it joins machines to.
    pub pool_id: PoolId,
    /// What the user called it.
    pub name: String,
    /// Visible start of the secret.
    pub prefix: TokenPrefix,
    /// SHA-256 of the secret.
    pub token_hash: TokenHash,
    /// Single or many machines.
    pub kind: JoinTokenKind,
    /// Always 1 for single-use.
    pub max_uses: i64,
    /// Machines that joined with it so far.
    pub use_count: i64,
    /// Given to machines that join with it.
    pub default_labels: Json<Vec<Label>>,
    /// No joins after this.
    pub expires_at: Timestamp,
    /// No joins after this either.
    pub revoked_at: Option<Timestamp>,
    /// Who made it.
    pub created_by: UserId,
    /// Created.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

impl JoinToken {
    /// Why this token can't be used at `now`, or `None` if it can. The store checks the
    /// same rules atomically when spending a use; this explains a refusal.
    pub fn unusable(&self, now: Timestamp) -> Option<JoinErrorKind> {
        if let Some(revoked_at) = self.revoked_at {
            return Some(JoinErrorKind::TokenRevoked { revoked_at });
        }
        if self.expires_at <= now {
            return Some(JoinErrorKind::TokenExpired { expired_at: self.expires_at });
        }
        if self.use_count >= self.max_uses {
            return Some(JoinErrorKind::TokenUsedUp { max_uses: self.max_uses });
        }
        None
    }
}

/// What it takes to create a join token.
#[derive(Debug, Clone)]
pub struct NewJoinToken {
    /// Pool it joins machines to.
    pub pool_id: PoolId,
    /// What the user called it.
    pub name: String,
    /// Visible start of the secret.
    pub prefix: TokenPrefix,
    /// SHA-256 of the secret.
    pub token_hash: TokenHash,
    /// Single or many machines.
    pub kind: JoinTokenKind,
    /// Ignored (always 1) for single-use.
    pub max_uses: i64,
    /// Given to machines that join with it.
    pub default_labels: Vec<Label>,
    /// No joins after this.
    pub expires_at: Timestamp,
    /// Who made it.
    pub created_by: UserId,
}

/// The five steps of joining, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "join.ts")]
pub enum JoinStep {
    /// Agent reached the control plane with the token.
    Connected,
    /// WireGuard key pair made on the machine, public key sent.
    Keys,
    /// Mesh IP allocated from the pool's range.
    Ipam,
    /// Peer list pushed to it and to existing machines.
    Peers,
    /// First WireGuard handshake with the hub: it's on the mesh.
    Handshake,
}

impl JoinStep {
    /// Every step, in order.
    pub const ALL: [Self; 5] = [Self::Connected, Self::Keys, Self::Ipam, Self::Peers, Self::Handshake];
}

/// Where one step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "join.ts")]
pub enum StepStatus {
    /// Not started.
    Pending,
    /// Started, not finished.
    Running,
    /// Finished fine.
    Done,
    /// Finished badly; see the attempt's `last_error`.
    Failed,
}

/// One entry of `join_attempts.steps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepState {
    /// Which step.
    pub step: JoinStep,
    /// Where it is.
    pub status: StepStatus,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it finished.
    pub finished_at: Option<Timestamp>,
}

/// How a whole attempt is going, from its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinAttemptStatus {
    /// Some step not done yet, none failed.
    InProgress,
    /// Every step done.
    Succeeded,
    /// A step failed.
    Failed,
}

/// Any step failed = failed; every step done = succeeded; otherwise in progress.
/// No steps at all is never success.
pub fn status_of(steps: &[StepState]) -> JoinAttemptStatus {
    let mut all_done = !steps.is_empty();
    for step in steps {
        match step.status {
            StepStatus::Failed => return JoinAttemptStatus::Failed,
            StepStatus::Done => {}
            StepStatus::Pending | StepStatus::Running => all_done = false,
        }
    }
    if all_done { JoinAttemptStatus::Succeeded } else { JoinAttemptStatus::InProgress }
}

/// The error code alone, for activity events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinErrorCode {
    /// See [`JoinErrorKind::TokenInvalid`].
    TokenInvalid,
    /// See [`JoinErrorKind::TokenExpired`].
    TokenExpired,
    /// See [`JoinErrorKind::TokenUsedUp`].
    TokenUsedUp,
    /// See [`JoinErrorKind::TokenRevoked`].
    TokenRevoked,
    /// See [`JoinErrorKind::PoolFull`].
    PoolFull,
    /// See [`JoinErrorKind::HandshakeTimeout`].
    HandshakeTimeout,
    /// See [`JoinErrorKind::AgentUnsupported`].
    AgentUnsupported,
    /// See [`JoinErrorKind::TimedOut`].
    TimedOut,
    /// See [`JoinErrorKind::NoHub`].
    NoHub,
    /// See [`JoinErrorKind::NameTaken`].
    NameTaken,
    /// See [`JoinErrorKind::KeyInUse`].
    KeyInUse,
}

/// `join_attempts.last_error`: which step failed, when, and why. People see text from
/// [`JoinErrorKind::message`] and [`JoinErrorKind::hint`]; no free text is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, laravel::db::Json)]
pub struct JoinError {
    /// The step that failed.
    pub step: JoinStep,
    /// When.
    pub at: Timestamp,
    /// Why, with the facts.
    #[serde(flatten)]
    pub kind: JoinErrorKind,
}

/// Why a join failed. Stored as `{"code": "handshake_timeout", "after": 60, ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum JoinErrorKind {
    /// No token with that secret.
    TokenInvalid,
    /// Past its expiry.
    TokenExpired {
        /// When it expired.
        expired_at: Timestamp,
    },
    /// Every use spent.
    TokenUsedUp {
        /// Its cap.
        max_uses: i64,
    },
    /// Revoked by a person.
    TokenRevoked {
        /// When.
        revoked_at: Timestamp,
    },
    /// No free address left in the pool.
    PoolFull {
        /// The pool's network.
        mesh_cidr: Cidr,
    },
    /// The machine never completed a handshake with the hub.
    HandshakeTimeout {
        /// How long we waited.
        after: Secs,
        /// The hub it should have reached.
        hub_endpoint: Endpoint,
    },
    /// The agent is too old.
    AgentUnsupported {
        /// What it runs.
        version: AgentVersion,
        /// What we need.
        minimum: AgentVersion,
    },
    /// A step stalled with no answer from the agent.
    TimedOut {
        /// How long we waited.
        after: Secs,
    },
    /// The pool has no hub yet and this machine can't be one (no public IP).
    NoHub,
    /// Another machine in the pool has this name.
    NameTaken {
        /// The name.
        name: MachineName,
    },
    /// Another machine already uses this WireGuard key.
    KeyInUse,
}

impl JoinErrorKind {
    /// The code alone.
    pub fn code(&self) -> JoinErrorCode {
        match self {
            Self::TokenInvalid => JoinErrorCode::TokenInvalid,
            Self::TokenExpired { .. } => JoinErrorCode::TokenExpired,
            Self::TokenUsedUp { .. } => JoinErrorCode::TokenUsedUp,
            Self::TokenRevoked { .. } => JoinErrorCode::TokenRevoked,
            Self::PoolFull { .. } => JoinErrorCode::PoolFull,
            Self::HandshakeTimeout { .. } => JoinErrorCode::HandshakeTimeout,
            Self::AgentUnsupported { .. } => JoinErrorCode::AgentUnsupported,
            Self::TimedOut { .. } => JoinErrorCode::TimedOut,
            Self::NoHub => JoinErrorCode::NoHub,
            Self::NameTaken { .. } => JoinErrorCode::NameTaken,
            Self::KeyInUse => JoinErrorCode::KeyInUse,
        }
    }

    /// What went wrong, for people.
    pub fn message(&self) -> String {
        match self {
            Self::TokenInvalid => "The join token isn't valid.".into(),
            Self::TokenExpired { .. } => "The join token has expired.".into(),
            Self::TokenUsedUp { max_uses } => format!("The join token was already used {max_uses} times."),
            Self::TokenRevoked { .. } => "The join token was revoked.".into(),
            Self::PoolFull { mesh_cidr } => format!("No free addresses left in {mesh_cidr}."),
            Self::HandshakeTimeout { after, hub_endpoint } => {
                format!("UDP to the hub is blocked: no WireGuard handshake with {hub_endpoint} after {}s.", after.0)
            }
            Self::AgentUnsupported { version, minimum } => {
                format!("Agent {version} is too old; {minimum} or newer is needed.")
            }
            Self::TimedOut { after } => format!("No answer from the agent after {}s.", after.0),
            Self::NoHub => "The pool has no hub yet, and this machine is behind NAT.".into(),
            Self::NameTaken { name } => format!("A machine called {name} is already in this pool."),
            Self::KeyInUse => "Another machine already uses this WireGuard key.".into(),
        }
    }

    /// How to fix it, for people.
    pub fn hint(&self) -> Option<String> {
        match self {
            Self::TokenInvalid | Self::TokenExpired { .. } | Self::TokenUsedUp { .. } | Self::TokenRevoked { .. } => {
                Some("Create a new join token and run the install command again.".into())
            }
            Self::PoolFull { .. } => Some("Remove unused machines from the pool.".into()),
            Self::HandshakeTimeout { hub_endpoint, .. } => {
                Some(format!("Allow outgoing UDP to {hub_endpoint} from this machine."))
            }
            Self::AgentUnsupported { .. } => Some("Update the agent and run the install command again.".into()),
            Self::TimedOut { .. } => None,
            Self::NoHub => Some("Add a machine with a public IP first (a VPS works); it becomes the hub.".into()),
            Self::NameTaken { .. } => Some("Pick another name with --name, or remove the old machine.".into()),
            Self::KeyInUse => Some("Delete the agent's state file to make a new key, then join again.".into()),
        }
    }
}

/// One machine's try at joining.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct JoinAttempt {
    /// Internal id.
    pub id: JoinAttemptId,
    /// Public id.
    pub uuid: JoinAttemptUuid,
    /// Token it used.
    pub join_token_id: JoinTokenId,
    /// `None` if rejected before a machine row exists.
    pub machine_id: Option<MachineId>,
    /// Where the agent connected from.
    pub source_ip: Option<IpAddress>,
    /// Always all five steps, in order.
    pub steps: Json<Vec<StepState>>,
    /// The failure, if any.
    pub last_error: Option<Json<JoinError>>,
    /// Started.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

impl JoinAttempt {
    /// How it's going.
    pub fn status(&self) -> JoinAttemptStatus {
        status_of(&self.steps.0)
    }

    /// The steps a new attempt starts with: all five, pending.
    pub fn initial_steps() -> Vec<StepState> {
        JoinStep::ALL
            .into_iter()
            .map(|step| StepState { step, status: StepStatus::Pending, started_at: None, finished_at: None })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_start_pending_and_in_order() {
        let s = JoinAttempt::initial_steps();
        assert_eq!(s.iter().map(|x| x.step).collect::<Vec<_>>(), JoinStep::ALL);
        assert!(s.iter().all(|x| x.status == StepStatus::Pending));
    }

    #[test]
    fn attempt_status_from_steps() {
        use StepStatus::{Done, Failed, Pending, Running};
        let status = |statuses: &[StepStatus]| {
            let steps: Vec<StepState> = JoinAttempt::initial_steps()
                .into_iter()
                .zip(statuses)
                .map(|(s, &status)| StepState { status, ..s })
                .collect();
            status_of(&steps)
        };
        assert_eq!(status(&[Done, Done, Done, Done, Done]), JoinAttemptStatus::Succeeded);
        assert_eq!(status(&[Done, Done, Running, Pending, Pending]), JoinAttemptStatus::InProgress);
        assert_eq!(status(&[Done, Done, Done, Failed, Pending]), JoinAttemptStatus::Failed);
        assert_eq!(status(&[]), JoinAttemptStatus::InProgress, "no steps is never success");
    }

    #[test]
    fn join_error_is_typed_json() {
        let e = JoinError {
            step: JoinStep::Handshake,
            at: Timestamp(1_795_000_000),
            kind: JoinErrorKind::HandshakeTimeout {
                after: Secs(60),
                hub_endpoint: "203.0.113.10:51820".parse().expect("endpoint"),
            },
        };
        let v = serde_json::to_value(&e).expect("json");
        assert_eq!(v["code"], "handshake_timeout");
        assert_eq!(v["step"], "handshake");
        assert_eq!(v["after"], 60);
        assert_eq!(serde_json::from_value::<JoinError>(v).expect("back"), e);
        assert_eq!(
            e.kind.message(),
            "UDP to the hub is blocked: no WireGuard handshake with 203.0.113.10:51820 after 60s."
        );
    }

    #[test]
    fn token_refusal_reasons() {
        let token = |revoked: Option<i64>, expires: i64, used: i64| JoinToken {
            id: JoinTokenId(1),
            uuid: JoinTokenUuid::new(),
            pool_id: PoolId(1),
            name: "t".into(),
            prefix: TokenPrefix("join_x".into()),
            token_hash: TokenHash(vec![0; 32]),
            kind: JoinTokenKind::SingleUse,
            max_uses: 1,
            use_count: used,
            default_labels: Json(vec![]),
            expires_at: Timestamp(expires),
            revoked_at: revoked.map(Timestamp),
            created_by: UserId(1),
            created_at: Timestamp(0),
        };
        let now = Timestamp(100);
        assert_eq!(token(None, 200, 0).unusable(now), None);
        assert_eq!(token(None, 100, 0).unusable(now).map(|k| k.code()), Some(JoinErrorCode::TokenExpired));
        assert_eq!(token(None, 200, 1).unusable(now).map(|k| k.code()), Some(JoinErrorCode::TokenUsedUp));
        assert_eq!(token(Some(50), 200, 0).unusable(now).map(|k| k.code()), Some(JoinErrorCode::TokenRevoked));
    }
}
