//! Typed ids. A `MachineId` can never be passed where a `PoolId` is expected.
//!
//! Two kinds per table: an internal `i64` id for joins and foreign keys, never sent
//! to a client (no `Serialize`), and a public UUIDv7 for URLs and JSON.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Internal integer id: joins and foreign keys only. Deliberately not `Serialize`.
macro_rules! internal_id {
    ($($name:ident => $table:literal),* $(,)?) => {$(
        #[doc = concat!("Internal id of a `", $table, "` row. Never leaves the server.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, sqlx::Type, laravel::Newtype)]
        #[sqlx(transparent)]
        pub struct $name(pub i64);
    )*};
}

/// Public UUIDv7: the only id in URLs and API responses.
macro_rules! public_id {
    ($($name:ident => $table:literal),* $(,)?) => {$(
        #[doc = concat!("Public id of a `", $table, "` row, used in URLs and JSON.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, sqlx::Type, Serialize, Deserialize, ts_rs::TS)]
        #[sqlx(transparent)]
        #[serde(transparent)]
        #[ts(type = "string", export, export_to = "scalars.ts")]
        pub struct $name(pub Uuid);

        impl $name {
            /// A new id. Time-ordered, so new rows land at the end of the index.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, uuid::Error> {
                s.parse().map(Self)
            }
        }
    )*};
}

internal_id!(
    UserId => "users",
    TeamId => "teams",
    PoolId => "pools",
    MachineId => "machines",
    JoinTokenId => "join_tokens",
    JoinAttemptId => "join_attempts",
    MeshLinkId => "mesh_links",
    AgentConnectionId => "agent_connections",
    PingRunId => "ping_runs",
    TerminalSessionId => "terminal_sessions",
    ActivityEventId => "activity_events",
    NotificationId => "notifications",
    AccessRuleId => "access_rules",
    AlertChannelId => "alert_channels",
    AlertRuleId => "alert_rules",
    AlertDeliveryId => "alert_deliveries",
    LogSourceId => "log_sources",
    LogLineId => "log_lines",
);

public_id!(
    UserUuid => "users",
    TeamUuid => "teams",
    PoolUuid => "pools",
    MachineUuid => "machines",
    JoinTokenUuid => "join_tokens",
    JoinAttemptUuid => "join_attempts",
    PingRunUuid => "ping_runs",
    TerminalSessionUuid => "terminal_sessions",
    ActivityEventUuid => "activity_events",
    NotificationUuid => "notifications",
    AccessRuleUuid => "access_rules",
    AlertChannelUuid => "alert_channels",
    AlertDeliveryUuid => "alert_deliveries",
    LogSourceUuid => "log_sources",
);
