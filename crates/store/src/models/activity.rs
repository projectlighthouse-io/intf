//! `activity_events` and `notifications`: the activity log and the in-app feed.

use domain::{
    activity::{Activity, Actor},
    alerts::NotificationTone,
    ids::{ActivityEventId, ActivityEventUuid, MachineId, NotificationId, NotificationUuid, PoolId, TeamId, UserId},
    store::StoreError,
    time::Timestamp,
};
use laravel::model::model;

/// One activity log row. `actor_kind` and `actor_user_id` (with `machine_id` for an agent)
/// hold the [`Actor`]; `action` and `data` the [`Activity`].
#[model(table = "activity_events")]
pub(crate) struct ActivityEvent {
    pub id: i64,
    pub uuid: ActivityEventUuid,
    #[serde(skip)]
    pub team_id: TeamId,
    #[serde(skip)]
    pub pool_id: Option<PoolId>,
    #[serde(skip)]
    pub machine_id: Option<MachineId>,
    pub actor_kind: String,
    #[serde(skip)]
    pub actor_user_id: Option<UserId>,
    pub action: String,
    pub data: String,
    pub ip: Option<String>,
    pub created_at: laravel::time::Timestamp,
}

impl TryFrom<ActivityEvent> for domain::activity::ActivityEvent {
    type Error = StoreError;

    fn try_from(row: ActivityEvent) -> Result<Self, StoreError> {
        let ActivityEvent {
            id,
            uuid,
            team_id,
            pool_id,
            machine_id,
            actor_kind,
            actor_user_id,
            action,
            data,
            ip,
            created_at,
            ..
        } = row;
        let actor = match actor_kind.as_str() {
            "user" => Actor::User(actor_user_id.ok_or_else(|| StoreError::Corrupt("user event without user".into()))?),
            // The table guarantees an agent event has its machine.
            "agent" => {
                Actor::Agent(machine_id.ok_or_else(|| StoreError::Corrupt("agent event without machine".into()))?)
            }
            "system" => Actor::System,
            other => return Err(StoreError::Corrupt(format!("actor_kind {other}"))),
        };
        let activity =
            Activity::from_columns(&action, &data).map_err(|e| StoreError::Corrupt(format!("{action}: {e}")))?;
        let ip = ip.map(|ip| ip.parse()).transpose().map_err(|e| StoreError::Corrupt(format!("ip: {e}")))?;
        Ok(Self {
            id: ActivityEventId(id),
            uuid,
            team_id,
            pool_id,
            machine_id,
            actor,
            activity,
            ip,
            created_at: Timestamp::from(created_at),
        })
    }
}

/// One person's notification.
#[model(table = "notifications")]
pub(crate) struct Notification {
    pub id: i64,
    pub uuid: NotificationUuid,
    #[serde(skip)]
    pub user_id: UserId,
    #[serde(skip)]
    pub activity_event_id: Option<ActivityEventId>,
    pub title: String,
    pub body: Option<String>,
    pub link: Option<String>,
    pub tone: NotificationTone,
    #[serde(skip)]
    pub read_at: Option<Timestamp>,
    pub created_at: laravel::time::Timestamp,
}

impl From<Notification> for domain::alerts::Notification {
    fn from(n: Notification) -> Self {
        Self {
            id: NotificationId(n.id),
            uuid: n.uuid,
            title: n.title,
            body: n.body,
            link: n.link,
            tone: n.tone,
            read_at: n.read_at,
            created_at: Timestamp::from(n.created_at),
        }
    }
}
