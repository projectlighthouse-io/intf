//! Typed ids. A `MachineId` can never be passed where a `PoolId` is expected.
//!
//! Two kinds per table: an internal `i64` id for joins and foreign keys, never sent
//! to a client (no `Serialize`), and a public UUIDv7 for URLs and JSON.
//!
//! Uuids are stored as Laravel stores them: hyphenated lowercase text on SQLite (36
//! characters), the native `UUID` type on Postgres. So the sqlx impls are per driver (sqlx's
//! own `Uuid` is a 16-byte BLOB on SQLite), and `laravel::Newtype` lets models filter by and
//! read them.

use serde::{Deserialize, Serialize};
use sqlx::{Decode, Encode, Postgres, Sqlite, Type, encode::IsNull, error::BoxDynError};
use uuid::Uuid;

/// sqlx impls for a `struct $name(pub Uuid)`: text on SQLite, `UUID` on Postgres.
macro_rules! uuid_column {
    ($($name:ident),* $(,)?) => {$(
        impl Type<Sqlite> for $name {
            fn type_info() -> <Sqlite as sqlx::Database>::TypeInfo {
                <str as Type<Sqlite>>::type_info()
            }

            fn compatible(ty: &<Sqlite as sqlx::Database>::TypeInfo) -> bool {
                <str as Type<Sqlite>>::compatible(ty)
            }
        }

        impl<'q> Encode<'q, Sqlite> for $name {
            fn encode_by_ref(
                &self,
                buf: &mut <Sqlite as sqlx::Database>::ArgumentBuffer,
            ) -> Result<IsNull, BoxDynError> {
                <String as Encode<'q, Sqlite>>::encode(self.0.hyphenated().to_string(), buf)
            }
        }

        impl<'r> Decode<'r, Sqlite> for $name {
            fn decode(value: <Sqlite as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
                Ok(Self(<&str as Decode<'r, Sqlite>>::decode(value)?.parse()?))
            }
        }

        impl Type<Postgres> for $name {
            fn type_info() -> <Postgres as sqlx::Database>::TypeInfo {
                <Uuid as Type<Postgres>>::type_info()
            }

            fn compatible(ty: &<Postgres as sqlx::Database>::TypeInfo) -> bool {
                <Uuid as Type<Postgres>>::compatible(ty)
            }
        }

        impl<'q> Encode<'q, Postgres> for $name {
            fn encode_by_ref(
                &self,
                buf: &mut <Postgres as sqlx::Database>::ArgumentBuffer,
            ) -> Result<IsNull, BoxDynError> {
                <Uuid as Encode<'q, Postgres>>::encode_by_ref(&self.0, buf)
            }
        }

        impl<'r> Decode<'r, Postgres> for $name {
            fn decode(value: <Postgres as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
                Ok(Self(<Uuid as Decode<'r, Postgres>>::decode(value)?))
            }
        }
    )*};
}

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
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ts_rs::TS, laravel::Newtype)]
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

        uuid_column!($name);
    )*};
}

/// A uuid with no id type of its own (a team's, a passkey's, a session's), bound and read in
/// raw SQL the way the database stores uuids: text on SQLite, `UUID` on Postgres. Wrap the
/// `Uuid` to bind it (`.bind(StoredUuid(id))`), take `.0` from what you read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, laravel::Newtype)]
#[serde(transparent)]
pub struct StoredUuid(pub Uuid);

impl StoredUuid {
    /// A new time-ordered (v7) uuid.
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }
}

impl Default for StoredUuid {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for StoredUuid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::str::FromStr for StoredUuid {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, uuid::Error> {
        s.parse().map(Self)
    }
}

uuid_column!(StoredUuid);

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
