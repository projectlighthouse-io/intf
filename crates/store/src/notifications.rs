use domain::{
    alerts::{NewNotification, Notification},
    ids::{NotificationUuid, UserId},
    store::{NotificationStore, StoreResult},
    time::Timestamp,
};
use laravel::{db, model::Model};

use crate::{SqliteStore, models};

impl NotificationStore for SqliteStore {
    async fn notify(&self, users: &[UserId], new: NewNotification, now: Timestamp) -> StoreResult<()> {
        self.in_app(async move {
            if users.is_empty() {
                return Ok(());
            }
            // One insert for every user: all of them get it, or none.
            let rows: Vec<db::Values> = users
                .iter()
                .map(|user| {
                    db::values! {
                        uuid: NotificationUuid::new(),
                        user_id: *user,
                        activity_event_id: new.activity_event_id,
                        title: new.title.as_str(),
                        body: new.body.as_deref(),
                        link: new.link.as_deref(),
                        tone: new.tone,
                        created_at: now.to_laravel(),
                    }
                })
                .collect();
            db::table(models::Notification::META.table).insert(rows).await.map(drop).map_err(models::db)
        })
        .await
    }

    async fn notifications(
        &self,
        user: UserId,
        before: Option<NotificationUuid>,
        limit: i64,
    ) -> StoreResult<Vec<Notification>> {
        self.in_app(async move {
            use models::Notification as Row;
            let rows = Row::query()
                .filter(Row::user_id.eq(user))
                .when_some(before, |q, before| {
                    // A cursor that names no notification matches nothing.
                    q.filter(Row::id.expr().lt(Row::query().filter(Row::uuid.eq(before)).select_column(Row::id)))
                })
                .order_by(Row::id.desc())
                .limit(u64::try_from(limit).unwrap_or(0))
                .get()
                .await
                .map_err(models::db)?;
            Ok(rows.into_iter().map(Notification::from).collect())
        })
        .await
    }

    async fn unread_notifications(&self, user: UserId) -> StoreResult<i64> {
        self.in_app(async move {
            use models::Notification as Row;
            let n = Row::query()
                .filter(Row::user_id.eq(user) & Row::read_at.is_null())
                .count()
                .await
                .map_err(models::db)?;
            Ok(i64::try_from(n).unwrap_or(i64::MAX))
        })
        .await
    }

    async fn mark_read(&self, user: UserId, which: Option<NotificationUuid>, now: Timestamp) -> StoreResult<()> {
        self.in_app(async move {
            use models::Notification as Row;
            Row::query()
                .filter(Row::user_id.eq(user) & Row::read_at.is_null())
                .when_some(which, |q, which| q.filter(Row::uuid.eq(which)))
                .update()
                .read_at(now)
                .await
                .map(drop)
                .map_err(models::db)
        })
        .await
    }
}
