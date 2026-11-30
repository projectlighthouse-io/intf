use domain::{
    activity::{Activity, ActivityEvent, Actor, NewActivity},
    ids::{ActivityEventId, ActivityEventUuid, MachineId, PoolId, TeamId, UserId},
    store::{ActivityStore, StoreError, StoreResult},
    time::Timestamp,
};
use sqlx::{Row, sqlite::SqliteRow};

use crate::{SqliteStore, db};

/// Every column an `ActivityEvent` reads.
const EVENT: &str = "id, uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at";

fn event(row: &SqliteRow) -> StoreResult<ActivityEvent> {
    let machine_id: Option<MachineId> = row.try_get("machine_id").map_err(db)?;
    let actor = match row.try_get::<&str, _>("actor_kind").map_err(db)? {
        "user" => Actor::User(row.try_get::<UserId, _>("actor_user_id").map_err(db)?),
        // The table guarantees an agent event has its machine.
        "agent" => Actor::Agent(machine_id.ok_or_else(|| StoreError::Corrupt("agent event without machine".into()))?),
        "system" => Actor::System,
        other => return Err(StoreError::Corrupt(format!("actor_kind {other}"))),
    };
    let action: &str = row.try_get("action").map_err(db)?;
    let data: &str = row.try_get("data").map_err(db)?;
    let activity = Activity::from_columns(action, data).map_err(|e| StoreError::Corrupt(format!("{action}: {e}")))?;
    Ok(ActivityEvent {
        id: row.try_get("id").map_err(db)?,
        uuid: row.try_get("uuid").map_err(db)?,
        team_id: row.try_get("team_id").map_err(db)?,
        pool_id: row.try_get("pool_id").map_err(db)?,
        machine_id,
        actor,
        activity,
        ip: row.try_get("ip").map_err(db)?,
        created_at: row.try_get("created_at").map_err(db)?,
    })
}

impl ActivityStore for SqliteStore {
    async fn record(&self, e: NewActivity, now: Timestamp) -> StoreResult<ActivityEvent> {
        let (kind, user, machine) = match e.actor {
            Actor::User(user) => ("user", Some(user), e.machine_id),
            // An agent always acts on its own machine.
            Actor::Agent(machine) => ("agent", None, Some(machine)),
            Actor::System => ("system", None, e.machine_id),
        };
        let (action, data) = e.activity.to_columns().map_err(|err| StoreError::Corrupt(err.to_string()))?;
        let row = sqlx::query(&format!(
            "INSERT INTO activity_events (uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             RETURNING {EVENT}"
        ))
        .bind(ActivityEventUuid::new())
        .bind(e.team_id)
        .bind(e.pool_id)
        .bind(machine)
        .bind(kind)
        .bind(user)
        .bind(action)
        .bind(data)
        .bind(e.ip)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db)?;
        event(&row)
    }

    async fn pool_activity(
        &self,
        pool: PoolId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        let rows = sqlx::query(&format!(
            // The pool's events, and its team's own (sign-ins, two-factor, tokens), which have no pool.
            "SELECT {EVENT} \
             FROM activity_events \
             WHERE (pool_id = $1 OR (pool_id IS NULL AND team_id = (SELECT team_id FROM pools WHERE id = $1))) \
               AND ($2 IS NULL OR id < $2) \
             ORDER BY id DESC \
             LIMIT $3"
        ))
        .bind(pool)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        rows.iter().map(event).collect()
    }

    async fn activity_event(&self, uuid: ActivityEventUuid) -> StoreResult<Option<ActivityEvent>> {
        let row = sqlx::query(&format!("SELECT {EVENT} FROM activity_events WHERE uuid = $1"))
            .bind(uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)?;
        row.as_ref().map(event).transpose()
    }

    async fn activity(
        &self,
        team: TeamId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        let rows = sqlx::query(&format!(
            "SELECT {EVENT} \
             FROM activity_events \
             WHERE team_id = $1 AND ($2 IS NULL OR id < $2) \
             ORDER BY id DESC \
             LIMIT $3"
        ))
        .bind(team)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        rows.iter().map(event).collect()
    }
}
