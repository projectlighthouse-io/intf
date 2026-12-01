//! The activity log: append-only, one row per thing that happened.
//!
//! In the database an event is `action` (text) and `data` (JSON object). In Rust it is one
//! enum, [`Activity`], so each action carries exactly its own fields. serde's adjacent
//! tagging maps between the two.

use serde::{Deserialize, Serialize};

use crate::{
    ids::{
        AccessRuleUuid, ActivityEventId, ActivityEventUuid, JoinAttemptUuid, JoinTokenUuid, MachineId, MachineUuid,
        PingRunUuid, PoolId, TeamId, TerminalSessionUuid, UserId,
    },
    join::JoinErrorCode,
    mesh::TerminalEndReason,
    time::Timestamp,
    types::{IpAddress, MachineName},
};

/// Who did it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// A person.
    User(UserId),
    /// A machine's agent; the event's `machine_id` is that machine.
    Agent(MachineId),
    /// The control plane itself (jobs, timeouts).
    System,
}

/// What happened. Account events land in the person's current team's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "data")]
pub enum Activity {
    /// Someone signed in.
    #[serde(rename = "auth.signed_in")]
    SignedIn {
        /// How.
        method: SignInMethod,
        /// The browser, e.g. "Firefox on macOS". Missing in events from before it was kept.
        #[serde(default)]
        device: Option<String>,
        /// From a browser this person hadn't signed in from before.
        #[serde(default)]
        new_device: bool,
    },
    /// Someone signed out.
    #[serde(rename = "auth.signed_out")]
    SignedOut,
    /// Someone changed their password.
    #[serde(rename = "auth.password_changed")]
    PasswordChanged,
    /// Someone turned two-factor on.
    #[serde(rename = "auth.two_factor_enabled")]
    TwoFactorEnabled,
    /// Someone turned two-factor off.
    #[serde(rename = "auth.two_factor_disabled")]
    TwoFactorDisabled,
    /// Someone added a passkey.
    #[serde(rename = "auth.passkey_added")]
    PasskeyAdded,
    /// Someone removed a passkey.
    #[serde(rename = "auth.passkey_removed")]
    PasskeyRemoved,
    /// Someone made an API token.
    #[serde(rename = "auth.api_token_created")]
    ApiTokenCreated {
        /// Its name.
        name: String,
    },
    /// Someone revoked an API token.
    #[serde(rename = "auth.api_token_revoked")]
    ApiTokenRevoked,
    /// A team was created.
    #[serde(rename = "team.created")]
    TeamCreated,
    /// A pool was created.
    #[serde(rename = "pool.created")]
    PoolCreated,
    /// A pool was renamed.
    #[serde(rename = "pool.renamed")]
    PoolRenamed {
        /// Old name.
        from: String,
        /// New name.
        to: String,
    },
    /// A pool was deleted.
    #[serde(rename = "pool.deleted")]
    PoolDeleted,
    /// WireGuard keys were rotated.
    #[serde(rename = "pool.keys_rotated")]
    PoolKeysRotated,
    /// A different machine became the hub.
    #[serde(rename = "pool.hub_changed")]
    HubChanged {
        /// Previous hub.
        from: Option<MachineUuid>,
        /// New hub.
        to: MachineUuid,
    },
    /// A join token was made.
    #[serde(rename = "join_token.created")]
    JoinTokenCreated {
        /// The token.
        token: JoinTokenUuid,
    },
    /// A join token was revoked.
    #[serde(rename = "join_token.revoked")]
    JoinTokenRevoked {
        /// The token.
        token: JoinTokenUuid,
    },
    /// A machine joined.
    #[serde(rename = "machine.joined")]
    MachineJoined {
        /// Token it used.
        token: JoinTokenUuid,
    },
    /// A join failed.
    #[serde(rename = "machine.join_failed")]
    MachineJoinFailed {
        /// The attempt.
        attempt: JoinAttemptUuid,
        /// Why.
        code: JoinErrorCode,
    },
    /// A machine came back online.
    #[serde(rename = "machine.online")]
    MachineOnline {
        /// Its last heartbeat before it went offline, if known.
        offline_since: Option<Timestamp>,
    },
    /// A machine went offline.
    #[serde(rename = "machine.offline")]
    MachineOffline {
        /// Its last handshake.
        last_handshake_at: Option<Timestamp>,
    },
    /// A machine was renamed.
    #[serde(rename = "machine.renamed")]
    MachineRenamed {
        /// Old name.
        from: MachineName,
        /// New name.
        to: MachineName,
    },
    /// A machine was removed.
    #[serde(rename = "machine.removed")]
    MachineRemoved,
    /// Someone ran a ping.
    #[serde(rename = "ping.sent")]
    PingSent {
        /// The run.
        run: PingRunUuid,
    },
    /// A terminal was opened.
    #[serde(rename = "terminal.opened")]
    TerminalOpened {
        /// The session.
        session: TerminalSessionUuid,
    },
    /// A terminal was closed.
    #[serde(rename = "terminal.closed")]
    TerminalClosed {
        /// The session.
        session: TerminalSessionUuid,
        /// Why.
        reason: TerminalEndReason,
    },
    /// An access rule was added.
    #[serde(rename = "access_rule.added")]
    AccessRuleAdded {
        /// The rule.
        rule: AccessRuleUuid,
        /// Its name.
        name: String,
    },
    /// An access rule was changed.
    #[serde(rename = "access_rule.changed")]
    AccessRuleChanged {
        /// The rule.
        rule: AccessRuleUuid,
        /// Its name.
        name: String,
    },
    /// An access rule was deleted.
    #[serde(rename = "access_rule.deleted")]
    AccessRuleDeleted {
        /// Its name.
        name: String,
    },
    /// A machine went into maintenance (or its window changed).
    #[serde(rename = "machine.maintenance_started")]
    MaintenanceStarted {
        /// When it ends by itself.
        until: Option<Timestamp>,
        /// Only its hub link carries traffic.
        isolated: bool,
    },
    /// Someone started rolling an agent version out to a pool.
    #[serde(rename = "pool.agent_rollout_started")]
    RolloutStarted {
        /// The version.
        version: String,
        /// How many machines.
        machines: usize,
    },
    /// A machine's agent came back on a new version.
    #[serde(rename = "machine.agent_updated")]
    AgentUpdated {
        /// The version.
        version: String,
    },
    /// Someone restarted a machine's agent.
    #[serde(rename = "machine.agent_restarted")]
    AgentRestartRequested,
    /// Someone rebooted a machine.
    #[serde(rename = "machine.reboot_requested")]
    RebootRequested,
    /// A machine came out of maintenance.
    #[serde(rename = "machine.maintenance_ended")]
    MaintenanceEnded {
        /// Its end time came, rather than someone ending it.
        expired: bool,
    },
    /// The pool switched between allowing everything and default-deny.
    #[serde(rename = "pool.access_mode_changed")]
    AccessModeChanged {
        /// The new mode.
        mode: crate::access::AccessMode,
    },
}

impl Activity {
    /// The `action` and `data` column values.
    pub fn to_columns(&self) -> Result<(String, String), serde_json::Error> {
        let serde_json::Value::Object(mut obj) = serde_json::to_value(self)? else {
            unreachable!("an adjacently tagged enum serializes to an object")
        };
        let Some(serde_json::Value::String(action)) = obj.remove("action") else {
            unreachable!("adjacent tagging always writes the tag")
        };
        // Unit variants have no `data`; the column holds `{}` for them.
        let data = obj.remove("data").unwrap_or_else(|| serde_json::json!({}));
        Ok((action, data.to_string()))
    }

    /// Back from the `action` and `data` column values.
    pub fn from_columns(action: &str, data: &str) -> Result<Self, serde_json::Error> {
        let data: serde_json::Value = serde_json::from_str(data)?;
        let mut obj = serde_json::Map::new();
        obj.insert("action".into(), action.into());
        // `{}` means "no data" for unit variants; a variant with fields needs it kept.
        if !data.as_object().is_some_and(serde_json::Map::is_empty) {
            obj.insert("data".into(), data);
        }
        match serde_json::from_value(serde_json::Value::Object(obj.clone())) {
            Ok(a) => Ok(a),
            // A variant whose fields are all optional could have been stored as `{}`.
            Err(_) => {
                obj.insert("data".into(), serde_json::json!({}));
                serde_json::from_value(serde_json::Value::Object(obj))
            }
        }
    }
}

/// How someone signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInMethod {
    /// Email and password (and a code, if two-factor is on).
    Password,
    /// A passkey.
    Passkey,
    /// GitHub.
    Github,
    /// Google.
    Google,
}

/// One activity log row.
#[derive(Debug, Clone)]
pub struct ActivityEvent {
    /// Internal id.
    pub id: ActivityEventId,
    /// Public id.
    pub uuid: ActivityEventUuid,
    /// Whose log it is in.
    pub team_id: TeamId,
    /// Pool it concerns.
    pub pool_id: Option<PoolId>,
    /// Machine it concerns.
    pub machine_id: Option<MachineId>,
    /// Who did it.
    pub actor: Actor,
    /// What happened.
    pub activity: Activity,
    /// Where the request came from, for user actions.
    pub ip: Option<IpAddress>,
    /// When.
    pub created_at: Timestamp,
}

/// What it takes to record an event.
#[derive(Debug, Clone)]
pub struct NewActivity {
    /// Whose log it goes in.
    pub team_id: TeamId,
    /// Pool it concerns.
    pub pool_id: Option<PoolId>,
    /// Machine it concerns. Required for an agent actor.
    pub machine_id: Option<MachineId>,
    /// Who did it.
    pub actor: Actor,
    /// What happened.
    pub activity: Activity,
    /// Where the request came from.
    pub ip: Option<IpAddress>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_into_action_and_data_and_back() {
        let t = JoinTokenUuid::new();
        let a = Activity::MachineJoined { token: t };
        let (action, data) = a.to_columns().expect("columns");
        assert_eq!(action, "machine.joined");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&data).expect("json"), serde_json::json!({ "token": t }));
        assert_eq!(Activity::from_columns(&action, &data).expect("back"), a);
    }

    #[test]
    fn unit_variants_store_empty_object() {
        let (action, data) = Activity::PoolKeysRotated.to_columns().expect("columns");
        assert_eq!((action.as_str(), data.as_str()), ("pool.keys_rotated", "{}"));
        assert_eq!(Activity::from_columns(&action, &data).expect("back"), Activity::PoolKeysRotated);
    }

    #[test]
    fn optional_only_fields_round_trip() {
        let a = Activity::MachineOffline { last_handshake_at: None };
        let (action, data) = a.to_columns().expect("columns");
        assert_eq!(Activity::from_columns(&action, &data).expect("back"), a);
    }

    #[test]
    fn unknown_action_is_an_error() {
        assert!(Activity::from_columns("machine.exploded", "{}").is_err());
    }
}
