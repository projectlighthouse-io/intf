//! Alerts and notifications. A pool's rules say what to hear about and its channels say
//! where; an alert opens once when its condition starts and closes once when it ends.

use serde::{Deserialize, Serialize};

use crate::{
    ids::{
        ActivityEventId, AlertChannelId, AlertChannelUuid, AlertDeliveryId, AlertDeliveryUuid, AlertRuleId, MachineId,
        NotificationId, NotificationUuid, PoolId,
    },
    time::Timestamp,
};

/// What an alert watches.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    sqlx::Type,
    laravel::Enum,
    Serialize,
    Deserialize,
    ts_rs::TS,
)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "alerts.ts")]
pub enum AlertKind {
    /// No heartbeat for a while.
    MachineOffline,
    /// Back after an offline alert: sent when that alert closes.
    MachineOnline,
    /// The hub is offline, so machines behind NAT can't reach anyone.
    HubUnreachable,
    /// CPU over the threshold.
    CpuHigh,
    /// Memory over the threshold.
    MemoryHigh,
    /// Disk over the threshold.
    DiskHigh,
    /// A machine's link to the hub has no recent handshake.
    LinkDown,
    /// A machine couldn't join.
    JoinFailed,
    /// A machine couldn't apply its access rules and took its mesh down.
    FirewallFailed,
    /// A machine runs an older agent than the panel.
    AgentOutdated,
    /// A machine joined.
    MachineJoined,
}

/// A kind's settings before anyone changes them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleDefaults {
    /// On or off.
    pub enabled: bool,
    /// For the `*_high` kinds.
    pub threshold_pct: Option<f64>,
    /// How long the condition must hold.
    pub for_secs: i64,
}

impl AlertKind {
    /// Every kind, in the order the Alerts page lists them.
    pub const ALL: [Self; 11] = [
        Self::MachineOffline,
        Self::MachineOnline,
        Self::HubUnreachable,
        Self::FirewallFailed,
        Self::LinkDown,
        Self::CpuHigh,
        Self::MemoryHigh,
        Self::DiskHigh,
        Self::JoinFailed,
        Self::MachineJoined,
        Self::AgentOutdated,
    ];

    /// The kind's defaults: the ones that need you on, the noisy ones off.
    pub fn defaults(self) -> RuleDefaults {
        let (enabled, threshold_pct, for_secs) = match self {
            Self::MachineOffline => (true, None, 180),
            Self::MachineOnline | Self::HubUnreachable | Self::FirewallFailed => (true, None, 0),
            Self::LinkDown => (false, None, 300),
            Self::CpuHigh => (false, Some(90.0), 600),
            Self::MemoryHigh => (false, Some(90.0), 600),
            Self::DiskHigh => (true, Some(90.0), 600),
            Self::JoinFailed => (true, None, 0),
            Self::MachineJoined | Self::AgentOutdated => (false, None, 0),
        };
        RuleDefaults { enabled, threshold_pct, for_secs }
    }

    /// Something that happens, rather than a condition that holds: it fires once and never
    /// closes.
    pub fn is_event(self) -> bool {
        matches!(self, Self::JoinFailed | Self::MachineJoined)
    }

    /// Whether it has a threshold.
    pub fn has_threshold(self) -> bool {
        matches!(self, Self::CpuHigh | Self::MemoryHigh | Self::DiskHigh)
    }
}

/// Where alerts go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "alerts.ts")]
pub enum ChannelKind {
    /// An email address.
    Email,
    /// A Discord webhook.
    Discord,
    /// A Slack incoming webhook.
    Slack,
    /// An ntfy topic.
    Ntfy,
    /// Any URL, sent JSON signed with HMAC-SHA256.
    Webhook,
}

/// A channel. Its settings stay sealed until it sends.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AlertChannel {
    /// Internal id.
    pub id: AlertChannelId,
    /// Public id.
    pub uuid: AlertChannelUuid,
    /// Its pool.
    pub pool_id: PoolId,
    /// What it is.
    pub kind: ChannelKind,
    /// What the page shows; never a secret.
    pub name: String,
    /// Its settings as JSON, sealed with the app key.
    pub config: Vec<u8>,
    /// Last delivery that went through.
    pub last_sent_at: Option<Timestamp>,
    /// Last delivery that gave up.
    pub last_failed_at: Option<Timestamp>,
    /// Why.
    pub last_error: Option<String>,
    /// Added.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

/// A pool's settings for one kind.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertRule {
    /// Internal id.
    pub id: AlertRuleId,
    /// Its pool.
    pub pool_id: PoolId,
    /// What it watches.
    pub kind: AlertKind,
    /// On or off.
    pub enabled: bool,
    /// For the `*_high` kinds.
    pub threshold_pct: Option<f64>,
    /// How long the condition must hold before it opens.
    pub for_secs: i64,
    /// Where it goes.
    pub channels: Vec<AlertChannelId>,
}

/// What a person sets on a rule.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSettings {
    /// On or off.
    pub enabled: bool,
    /// For the `*_high` kinds.
    pub threshold_pct: Option<f64>,
    /// How long the condition must hold.
    pub for_secs: i64,
    /// Where it goes; channels of the same pool (checked by the caller).
    pub channels: Vec<AlertChannelId>,
}

/// Which side of an alert a delivery reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, laravel::Enum, Serialize, Deserialize)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum DeliveryEvent {
    /// The condition started.
    Opened,
    /// It ended.
    Closed,
    /// "Send test".
    Test,
}

/// Where a delivery stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "alerts.ts")]
pub enum DeliveryStatus {
    /// Waiting for its turn (first try or a retry).
    Pending,
    /// Claimed by a sender.
    Sending,
    /// Went through.
    Sent,
    /// Gave up after the last retry.
    Failed,
}

/// A message to queue for one channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDelivery {
    /// Where.
    pub channel_id: AlertChannelId,
    /// About which machine.
    pub machine_id: Option<MachineId>,
    /// The activity event it reports.
    pub activity_event_id: Option<ActivityEventId>,
    /// Opened, closed or test.
    pub event: DeliveryEvent,
    /// One line.
    pub title: String,
    /// Details.
    pub body: String,
    /// Full URL of the page to look at.
    pub link: Option<String>,
}

/// A queued message.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Delivery {
    /// Internal id.
    pub id: AlertDeliveryId,
    /// Public id.
    pub uuid: AlertDeliveryUuid,
    /// Where.
    #[sqlx(rename = "alert_channel_id")]
    pub channel_id: AlertChannelId,
    /// About which machine.
    pub machine_id: Option<MachineId>,
    /// Opened, closed or test.
    pub event: DeliveryEvent,
    /// One line.
    pub title: String,
    /// Details.
    pub body: String,
    /// Full URL of the page to look at.
    pub link: Option<String>,
    /// Where it stands.
    pub status: DeliveryStatus,
    /// Tries so far, including the one in progress.
    pub attempts: i64,
    /// Why the last try failed.
    pub last_error: Option<String>,
    /// Queued.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
    /// Went through.
    pub sent_at: Option<Timestamp>,
}

/// A notification's dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "alerts.ts")]
pub enum NotificationTone {
    /// Plain news.
    Ink,
    /// Good news.
    Ok,
    /// Needs a look.
    Warn,
    /// Something broke.
    Danger,
}

/// A notification to give to people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNotification {
    /// The activity event it's about.
    pub activity_event_id: Option<ActivityEventId>,
    /// One line.
    pub title: String,
    /// Details.
    pub body: Option<String>,
    /// In-app path.
    pub link: Option<String>,
    /// Its dot.
    pub tone: NotificationTone,
}

/// One person's notification.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Notification {
    /// Internal id.
    pub id: NotificationId,
    /// Public id.
    pub uuid: NotificationUuid,
    /// One line.
    pub title: String,
    /// Details.
    pub body: Option<String>,
    /// In-app path.
    pub link: Option<String>,
    /// Its dot.
    pub tone: NotificationTone,
    /// Read.
    pub read_at: Option<Timestamp>,
    /// Made.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_only_where_they_mean_something() {
        for k in AlertKind::ALL {
            assert_eq!(k.defaults().threshold_pct.is_some(), k.has_threshold(), "{k:?}");
        }
    }
}
