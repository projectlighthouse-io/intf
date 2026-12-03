use domain::{
    activity::{Activity, ActivityEvent, Actor, NewActivity},
    ids::{ActivityEventId, ActivityEventUuid, MachineId, PoolId, TeamId, UserId},
    store::{ActivityStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
    types::IpAddress,
};

use crate::{SqliteStore, db};

/// Every column an `ActivityEvent` reads.
const EVENT: &str = "id, uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at";

/// An `activity_events` row as stored; [`event`] turns it into an [`ActivityEvent`].
#[derive(sqlx::FromRow)]
struct EventRow {
    id: ActivityEventId,
    uuid: ActivityEventUuid,
    team_id: TeamId,
    pool_id: Option<PoolId>,
    machine_id: Option<MachineId>,
    actor_kind: String,
    actor_user_id: Option<UserId>,
    action: String,
    data: String,
    ip: Option<IpAddress>,
    #[sqlx(try_from = "Stamp")]
    created_at: Timestamp,
}

fn event(row: EventRow) -> StoreResult<ActivityEvent> {
    let EventRow { id, uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at } =
        row;
    let actor = match actor_kind.as_str() {
        "user" => Actor::User(actor_user_id.ok_or_else(|| StoreError::Corrupt("user event without user".into()))?),
        // The table guarantees an agent event has its machine.
        "agent" => Actor::Agent(machine_id.ok_or_else(|| StoreError::Corrupt("agent event without machine".into()))?),
        "system" => Actor::System,
        other => return Err(StoreError::Corrupt(format!("actor_kind {other}"))),
    };
    let activity = Activity::from_columns(&action, &data).map_err(|e| StoreError::Corrupt(format!("{action}: {e}")))?;
    Ok(ActivityEvent { id, uuid, team_id, pool_id, machine_id, actor, activity, ip, created_at })
}

impl ActivityStore for SqliteStore {
    async fn record(&self, e: NewActivity, now: Timestamp) -> StoreResult<ActivityEvent> {
        run!(&self.pool, |p| {
            let (kind, user, machine) = match e.actor {
                Actor::User(user) => ("user", Some(user), e.machine_id),
                // An agent always acts on its own machine.
                Actor::Agent(machine) => ("agent", None, Some(machine)),
                Actor::System => ("system", None, e.machine_id),
            };
            let (action, data) = e.activity.to_columns().map_err(|err| StoreError::Corrupt(err.to_string()))?;
            let row = sqlx::query_as::<_, EventRow>(sqlx::AssertSqlSafe(&*format!(
            "INSERT INTO activity_events (uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             RETURNING {EVENT}"
        )))
        .bind(ActivityEventUuid::new())
        .bind(e.team_id)
        .bind(e.pool_id)
        .bind(machine)
        .bind(kind)
        .bind(user)
        .bind(action)
        .bind(data)
        .bind(e.ip)
        .bind(Stamp(now))
        .fetch_one(p)
        .await
        .map_err(db)?;
            event(row)
        })
    }

    async fn pool_activity(
        &self,
        pool: PoolId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        run!(&self.pool, |p| {
            let rows = sqlx::query_as::<_, EventRow>(sqlx::AssertSqlSafe(&*format!(
                // The pool's events, and its team's own (sign-ins, two-factor, tokens), which have no pool.
                "SELECT {EVENT} \
             FROM activity_events \
             WHERE (pool_id = $1 OR (pool_id IS NULL AND team_id = (SELECT team_id FROM pools WHERE id = $1))) \
               AND (CAST($2 AS BIGINT) IS NULL OR id < $2) \
             ORDER BY id DESC \
             LIMIT $3"
            )))
            .bind(pool)
            .bind(before)
            .bind(i64::from(limit))
            .fetch_all(p)
            .await
            .map_err(db)?;
            rows.into_iter().map(event).collect()
        })
    }

    async fn activity_event(&self, uuid: ActivityEventUuid) -> StoreResult<Option<ActivityEvent>> {
        run!(&self.pool, |p| {
            let row = sqlx::query_as::<_, EventRow>(sqlx::AssertSqlSafe(&*format!(
                "SELECT {EVENT} FROM activity_events WHERE uuid = $1"
            )))
            .bind(uuid)
            .fetch_optional(p)
            .await
            .map_err(db)?;
            row.map(event).transpose()
        })
    }

    async fn remember_device(&self, user: UserId, device: &str, now: Timestamp) -> StoreResult<(bool, bool)> {
        use laravel::{db, model::Model};

        use crate::models::{self, KnownDevice};
        let postgres = self.pool.is_postgres();
        db::transaction(async move |_| {
            models::write_lock(postgres).await?;
            // Write first: a SQLite transaction that reads before it writes can be refused.
            // Only (user_id, device) can conflict here; its CHECK and foreign key can't fail
            // for a signed-in user's described browser.
            let new = db::table(KnownDevice::META.table)
                .insert_or_ignore(db::values! { user_id: user, device: device, first_seen_at: now })
                .await?
                == 1;
            let known = KnownDevice::query().filter(KnownDevice::user_id.eq(user)).count().await?;
            Ok((new, known == u64::from(new)))
        })
        .await
        .map_err(models::db)
    }

    async fn latest_machine_event(&self, machine: MachineId, action: &str) -> StoreResult<Option<ActivityEventId>> {
        run!(&self.pool, |p| {
            sqlx::query_scalar(
                "SELECT id \
             FROM activity_events \
             WHERE machine_id = $1 AND action = $2 \
             ORDER BY id DESC \
             LIMIT 1",
            )
            .bind(machine)
            .bind(action)
            .fetch_optional(p)
            .await
            .map(|id| id.map(ActivityEventId))
            .map_err(db)
        })
    }

    async fn activity(
        &self,
        team: TeamId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        run!(&self.pool, |p| {
            let rows = sqlx::query_as::<_, EventRow>(sqlx::AssertSqlSafe(&*format!(
                "SELECT {EVENT} \
             FROM activity_events \
             WHERE team_id = $1 AND (CAST($2 AS BIGINT) IS NULL OR id < $2) \
             ORDER BY id DESC \
             LIMIT $3"
            )))
            .bind(team)
            .bind(before)
            .bind(i64::from(limit))
            .fetch_all(p)
            .await
            .map_err(db)?;
            rows.into_iter().map(event).collect()
        })
    }
}
