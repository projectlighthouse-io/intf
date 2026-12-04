use domain::{
    activity::{ActivityEvent, Actor, NewActivity},
    ids::{ActivityEventId, ActivityEventUuid, MachineId, PoolId, TeamId, UserId},
    store::{ActivityStore, StoreError, StoreResult},
    time::Timestamp,
};
use laravel::{
    db::{self, col},
    model::Model,
};

use crate::{
    SqliteStore,
    models::{self, ActivityEvent as Event},
};

/// Up to `limit` events matching `query`, newest first, older than `before`.
async fn page(
    query: db::Builder<Event>,
    before: Option<ActivityEventId>,
    limit: u32,
) -> StoreResult<Vec<ActivityEvent>> {
    let rows = query
        .when_some(before, |q, before| q.filter(Event::id.lt(before.0)))
        .order_by(Event::id.desc())
        .limit(u64::from(limit))
        .get()
        .await
        .map_err(models::db)?;
    rows.into_iter().map(ActivityEvent::try_from).collect()
}

impl ActivityStore for SqliteStore {
    async fn record(&self, e: NewActivity, now: Timestamp) -> StoreResult<ActivityEvent> {
        self.in_app(async move {
            let (kind, user, machine) = match e.actor {
                Actor::User(user) => ("user", Some(user), e.machine_id),
                // An agent always acts on its own machine.
                Actor::Agent(machine) => ("agent", None, Some(machine)),
                Actor::System => ("system", None, e.machine_id),
            };
            let (action, data) = e.activity.to_columns().map_err(|err| StoreError::Corrupt(err.to_string()))?;
            let row = Event::create()
                .uuid(ActivityEventUuid::new())
                .team_id(e.team_id)
                .pool_id(e.pool_id)
                .machine_id(machine)
                .actor_kind(kind)
                .actor_user_id(user)
                .action(action)
                .data(data)
                .ip(e.ip.map(|ip| ip.to_string()))
                .created_at(now.to_laravel())
                .await
                .map_err(models::db)?;
            row.try_into()
        })
        .await
    }

    async fn pool_activity(
        &self,
        pool: PoolId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        self.in_app(async move {
            // The pool's events, and its team's own (sign-ins, two-factor, tokens), which have no pool.
            let team = db::table("pools").select(["team_id"]).filter(col("id").eq(pool));
            let query = Event::query()
                .filter(Event::pool_id.eq(pool) | (Event::pool_id.is_null() & Event::team_id.expr().eq(team)));
            page(query, before, limit).await
        })
        .await
    }

    async fn activity_event(&self, uuid: ActivityEventUuid) -> StoreResult<Option<ActivityEvent>> {
        self.in_app(async move {
            let row = Event::query().filter(Event::uuid.eq(uuid)).first().await.map_err(models::db)?;
            row.map(ActivityEvent::try_from).transpose()
        })
        .await
    }

    async fn remember_device(&self, user: UserId, device: &str, now: Timestamp) -> StoreResult<(bool, bool)> {
        self.in_app(async move {
            use crate::models::KnownDevice;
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
        })
        .await
    }

    async fn latest_machine_event(&self, machine: MachineId, action: &str) -> StoreResult<Option<ActivityEventId>> {
        self.in_app(async move {
            let id = Event::query()
                .filter(Event::machine_id.eq(machine) & Event::action.eq(action))
                .order_by(Event::id.desc())
                .value(Event::id)
                .await
                .map_err(models::db)?;
            Ok(id.map(ActivityEventId))
        })
        .await
    }

    async fn activity(
        &self,
        team: TeamId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> StoreResult<Vec<ActivityEvent>> {
        self.in_app(async move { page(Event::query().filter(Event::team_id.eq(team)), before, limit).await }).await
    }
}
