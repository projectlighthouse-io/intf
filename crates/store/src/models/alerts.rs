//! `alert_channels`, `alert_rules`, `alert_rule_channels`, `alert_states`, `alert_deliveries`:
//! a pool's alert rules, where they're sent, which are open, and the send queue.

use domain::{
    alerts::{AlertChannel, AlertKind, ChannelKind, Delivery, DeliveryEvent, DeliveryStatus},
    ids::{
        ActivityEventId, AlertChannelId, AlertChannelUuid, AlertDeliveryId, AlertDeliveryUuid, AlertRuleId, MachineId,
        PoolId, UserId,
    },
    time::Timestamp,
};
use laravel::model::{Column, model};

use super::SoftDeletes;

/// Where a pool's alerts go. Soft-deleted: every query goes through [`super::alive`] unless it
/// means to see deleted channels.
#[model(table = "alert_channels")]
pub(crate) struct AlertChannelRow {
    pub id: i64,
    pub uuid: AlertChannelUuid,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub kind: ChannelKind,
    pub name: String,
    /// The channel's settings, sealed with `APP_KEY`: opaque here.
    #[serde(skip)]
    pub config: Vec<u8>,
    pub last_sent_at: Option<Timestamp>,
    pub last_failed_at: Option<Timestamp>,
    pub last_error: Option<String>,
    #[serde(skip)]
    pub created_by: UserId,
    pub created_at: laravel::time::Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletes for AlertChannelRow {
    const DELETED_AT: Column<Self, Option<Timestamp>> = Self::deleted_at;
}

impl From<AlertChannelRow> for AlertChannel {
    fn from(r: AlertChannelRow) -> Self {
        Self {
            id: AlertChannelId(r.id),
            uuid: r.uuid,
            pool_id: r.pool_id,
            kind: r.kind,
            name: r.name,
            config: r.config,
            last_sent_at: r.last_sent_at,
            last_failed_at: r.last_failed_at,
            last_error: r.last_error,
            created_at: Timestamp::from(r.created_at),
        }
    }
}

/// A pool's settings for one kind of alert. Its channels are in [`ALERT_RULE_CHANNELS`].
#[model(table = "alert_rules")]
pub(crate) struct AlertRuleRow {
    pub id: i64,
    #[serde(skip)]
    pub pool_id: PoolId,
    pub kind: AlertKind,
    pub enabled: bool,
    pub threshold_pct: Option<f64>,
    pub for_secs: i64,
    pub updated_at: laravel::time::Timestamp,
}

/// Which channels a rule sends to: a pivot table, `(alert_rule_id, alert_channel_id)` its
/// primary key, as Laravel keeps a many-to-many relation's join rows. A pivot row has no key of
/// its own, so it has no model (a `#[model]` needs one); it is read and written as a set through
/// `db::table`. A rule's channels are replaced with one delete and one insert, not
/// `#[belongs_to_many]`'s `sync`, which reads before it writes and needs the rule loaded.
pub(crate) const ALERT_RULE_CHANNELS: &str = "alert_rule_channels";

/// One firing of a rule on a machine; open while `closed_at` is null.
/// `(alert_rule_id, machine_id, opened_at)` is unique, and `(alert_rule_id, machine_id)` among
/// the open ones.
#[model(table = "alert_states")]
pub(crate) struct AlertStateRow {
    pub id: i64,
    pub alert_rule_id: i64,
    #[serde(skip)]
    pub machine_id: MachineId,
    pub opened_at: Timestamp,
    pub closed_at: Option<Timestamp>,
}

impl From<AlertStateRow> for (AlertRuleId, MachineId, Timestamp) {
    fn from(r: AlertStateRow) -> Self {
        (AlertRuleId(r.alert_rule_id), r.machine_id, r.opened_at)
    }
}

/// One message in the send queue.
#[model(table = "alert_deliveries")]
pub(crate) struct AlertDeliveryRow {
    pub id: i64,
    pub uuid: AlertDeliveryUuid,
    #[serde(skip)]
    pub alert_channel_id: AlertChannelId,
    #[serde(skip)]
    pub machine_id: Option<MachineId>,
    #[serde(skip)]
    pub activity_event_id: Option<ActivityEventId>,
    pub event: DeliveryEvent,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub status: DeliveryStatus,
    pub attempts: i64,
    pub next_attempt_at: Timestamp,
    pub claimed_until: Option<Timestamp>,
    pub last_error: Option<String>,
    pub created_at: laravel::time::Timestamp,
    pub sent_at: Option<Timestamp>,
}

impl From<AlertDeliveryRow> for Delivery {
    fn from(r: AlertDeliveryRow) -> Self {
        Self {
            id: AlertDeliveryId(r.id),
            uuid: r.uuid,
            channel_id: r.alert_channel_id,
            machine_id: r.machine_id,
            event: r.event,
            title: r.title,
            body: r.body,
            link: r.link,
            status: r.status,
            attempts: r.attempts,
            last_error: r.last_error,
            created_at: Timestamp::from(r.created_at),
            sent_at: r.sent_at,
        }
    }
}
