use domain::{
    alerts::{
        AlertChannel, AlertKind, AlertRule, ChannelKind, Delivery, DeliveryStatus, NewDelivery, NewNotification,
        Notification, RuleDefaults, RuleSettings,
    },
    ids::{
        ActivityEventId, AlertChannelId, AlertChannelUuid, AlertDeliveryId, AlertDeliveryUuid, AlertRuleId, MachineId,
        NotificationUuid, PoolId, UserId,
    },
    store::{AlertStore, NewChannel, NotificationStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
};
use laravel::{db, model::Model};

use crate::{
    BeginWrite, Pool, SqliteStore,
    models::{self, AlertChannelRow, AlertDeliveryRow, AlertRuleChannelRow, AlertRuleRow, AlertStateRow, alive},
};

/// Every column `Delivery` reads.
const DELIVERY: &str = "id, uuid, alert_channel_id, machine_id, event, title, body, link, status, attempts, \
                        last_error, created_at, sent_at";

/// Every column `Notification` reads.
const NOTIFICATION: &str = "id, uuid, title, body, link, tone, read_at, created_at";

/// The channel a delivery goes to, as a subquery.
fn channel_of(delivery: AlertDeliveryId) -> db::Builder {
    AlertDeliveryRow::query()
        .filter(AlertDeliveryRow::id.eq(delivery.0))
        .select_column(AlertDeliveryRow::alert_channel_id)
}

impl AlertStore for SqliteStore {
    async fn alert_channel_by_id(&self, channel: AlertChannelId) -> StoreResult<Option<(AlertChannel, bool)>> {
        // Deleted channels too: a queued delivery still names its channel.
        let row =
            AlertChannelRow::query().filter(AlertChannelRow::id.eq(channel.0)).first().await.map_err(models::db)?;
        Ok(row.map(|r| {
            let deleted = r.deleted_at.is_some();
            (r.into(), deleted)
        }))
    }

    async fn alert_channels(&self, pool: PoolId) -> StoreResult<Vec<AlertChannel>> {
        let rows = AlertChannelRow::query()
            .scope(alive)
            .filter(AlertChannelRow::pool_id.eq(pool))
            .order_by(AlertChannelRow::id)
            .get()
            .await
            .map_err(models::db)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn alert_channel(&self, pool: PoolId, uuid: AlertChannelUuid) -> StoreResult<AlertChannel> {
        AlertChannelRow::query()
            .scope(alive)
            .filter(AlertChannelRow::uuid.eq(uuid))
            .filter(AlertChannelRow::pool_id.eq(pool))
            .first_or_fail()
            .await
            .map(Into::into)
            .map_err(models::db)
    }

    async fn create_alert_channel(&self, new: NewChannel, now: Timestamp) -> StoreResult<AlertChannel> {
        AlertChannelRow::create()
            .uuid(AlertChannelUuid::new())
            .pool_id(new.pool_id)
            .kind(new.kind)
            .name(new.name)
            .config(new.config)
            .created_by(new.created_by)
            .created_at(now.to_laravel())
            .await
            .map(Into::into)
            .map_err(models::db)
    }

    async fn delete_alert_channel(&self, channel: AlertChannelId, now: Timestamp) -> StoreResult<()> {
        let postgres = self.pool.is_postgres();
        let deleted = db::transaction(async move |_| {
            models::write_lock(postgres).await?;
            let deleted = AlertChannelRow::query()
                .scope(alive)
                .filter(AlertChannelRow::id.eq(channel.0))
                .update()
                .deleted_at(now)
                .await?;
            if deleted == 0 {
                return Ok(false);
            }
            AlertRuleChannelRow::query().filter(AlertRuleChannelRow::alert_channel_id.eq(channel)).delete().await?;
            Ok(true)
        })
        .await
        .map_err(models::db)?;
        if deleted { Ok(()) } else { Err(StoreError::NotFound) }
    }

    async fn alert_rules(
        &self,
        pool: PoolId,
        defaults: fn(AlertKind) -> RuleDefaults,
        now: Timestamp,
    ) -> StoreResult<Vec<AlertRule>> {
        // A row for every kind the pool has none for yet, in one statement. Only (pool_id, kind)
        // can conflict: the defaults pass the table's checks (SQLite's INSERT OR IGNORE would
        // also skip a row that failed one).
        let missing: Vec<db::Values> = AlertKind::ALL
            .into_iter()
            .map(|kind| {
                let d = defaults(kind);
                db::values! {
                    pool_id: pool,
                    kind: kind,
                    enabled: d.enabled,
                    threshold_pct: d.threshold_pct,
                    for_secs: d.for_secs,
                    updated_at: now.to_laravel(),
                }
            })
            .collect();
        db::table(AlertRuleRow::META.table).insert_or_ignore(missing).await.map_err(models::db)?;
        let rows = AlertRuleRow::query().filter(AlertRuleRow::pool_id.eq(pool)).get().await.map_err(models::db)?;
        let pool_rules = AlertRuleRow::query().filter(AlertRuleRow::pool_id.eq(pool)).select_column(AlertRuleRow::id);
        let links = AlertRuleChannelRow::query()
            .filter(AlertRuleChannelRow::alert_rule_id.is_in(pool_rules))
            .order_by(AlertRuleChannelRow::alert_channel_id)
            .get()
            .await
            .map_err(models::db)?;
        let mut rules: Vec<AlertRule> = rows
            .into_iter()
            .map(|r| AlertRule {
                id: AlertRuleId(r.id),
                pool_id: r.pool_id,
                kind: r.kind,
                enabled: r.enabled,
                threshold_pct: r.threshold_pct,
                for_secs: r.for_secs,
                channels: links.iter().filter(|l| l.alert_rule_id == r.id).map(|l| l.alert_channel_id).collect(),
            })
            .collect();
        rules.sort_by_key(|r| AlertKind::ALL.iter().position(|k| *k == r.kind));
        Ok(rules)
    }

    async fn save_alert_rule(&self, rule: AlertRuleId, s: RuleSettings, now: Timestamp) -> StoreResult<()> {
        let postgres = self.pool.is_postgres();
        // The rule and its channels change together: one transaction. Its channels are replaced
        // (delete, then one insert), which is fewer statements than Laravel's `sync`.
        let saved = db::transaction(async move |_| {
            models::write_lock(postgres).await?;
            let saved = AlertRuleRow::query()
                .filter(AlertRuleRow::id.eq(rule.0))
                .update()
                .enabled(s.enabled)
                .threshold_pct(s.threshold_pct)
                .for_secs(s.for_secs)
                .updated_at(now.to_laravel())
                .await?;
            if saved == 0 {
                return Ok(false);
            }
            AlertRuleChannelRow::query().filter(AlertRuleChannelRow::alert_rule_id.eq(rule.0)).delete().await?;
            let links: Vec<db::Values> = s
                .channels
                .iter()
                .map(|channel| db::values! { alert_rule_id: rule.0, alert_channel_id: *channel })
                .collect();
            db::table(AlertRuleChannelRow::META.table).insert(links).await?;
            Ok(true)
        })
        .await
        .map_err(models::db)?;
        if saved { Ok(()) } else { Err(StoreError::NotFound) }
    }

    async fn open_alert(&self, rule: AlertRuleId, machine: MachineId, now: Timestamp) -> StoreResult<bool> {
        // Only the unique keys can fail here (the open-alert index, or the same firing twice).
        let opened = db::table(AlertStateRow::META.table)
            .insert_or_ignore(db::values! { alert_rule_id: rule.0, machine_id: machine, opened_at: now })
            .await
            .map_err(models::db)?;
        Ok(opened == 1)
    }

    async fn close_alert(&self, rule: AlertRuleId, machine: MachineId, now: Timestamp) -> StoreResult<bool> {
        let closed = AlertStateRow::query()
            .filter(AlertStateRow::alert_rule_id.eq(rule.0))
            .filter(AlertStateRow::machine_id.eq(machine))
            .filter(AlertStateRow::closed_at.is_null())
            .update()
            .closed_at(now)
            .await
            .map_err(models::db)?;
        Ok(closed == 1)
    }

    async fn open_alerts(&self, pool: PoolId) -> StoreResult<Vec<(AlertRuleId, MachineId, Timestamp)>> {
        let pool_rules = AlertRuleRow::query().filter(AlertRuleRow::pool_id.eq(pool)).select_column(AlertRuleRow::id);
        let rows = AlertStateRow::query()
            .filter(AlertStateRow::alert_rule_id.is_in(pool_rules))
            .filter(AlertStateRow::closed_at.is_null())
            .get()
            .await
            .map_err(models::db)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn enqueue_delivery(&self, new: NewDelivery, now: Timestamp) -> StoreResult<()> {
        db::table(AlertDeliveryRow::META.table)
            .insert(db::values! {
                uuid: AlertDeliveryUuid::new(),
                alert_channel_id: new.channel_id,
                machine_id: new.machine_id,
                activity_event_id: new.activity_event_id,
                event: new.event,
                title: new.title,
                body: new.body,
                link: new.link,
                next_attempt_at: now,
                created_at: now.to_laravel(),
            })
            .await
            .map(drop)
            .map_err(models::db)
    }

    async fn claim_deliveries(&self, now: Timestamp, hold: i64, limit: i64) -> StoreResult<Vec<Delivery>> {
        // Raw SQL (crates/store/RAW_SQL.md): one statement that claims and returns the rows, with
        // `FOR UPDATE SKIP LOCKED` on Postgres, which Laravel's builder can't write.
        // Postgres: rows another sender is claiming right now are skipped, not waited for.
        // SQLite: one writer at a time, so the statement alone is enough.
        let lock = if matches!(self.pool, Pool::Postgres(_)) { " FOR UPDATE SKIP LOCKED" } else { "" };
        let sql = format!(
            "UPDATE alert_deliveries \
             SET status = 'sending', attempts = attempts + 1, claimed_until = $2 \
             WHERE id IN (\
                 SELECT id \
                 FROM alert_deliveries \
                 WHERE (status = 'pending' AND next_attempt_at <= $1) OR (status = 'sending' AND claimed_until < $1) \
                 ORDER BY id \
                 LIMIT $3{lock}) \
             RETURNING {DELIVERY}"
        );
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*sql))
                .bind(now)
                .bind(Timestamp(now.0 + hold))
                .bind(limit)
                .fetch_all(p)
                .await
                .map_err(crate::db)
        })
    }

    async fn delivery_sent(&self, delivery: AlertDeliveryId, now: Timestamp) -> StoreResult<()> {
        let postgres = self.pool.is_postgres();
        db::transaction(async move |_| {
            models::write_lock(postgres).await?;
            AlertDeliveryRow::query()
                .filter(AlertDeliveryRow::id.eq(delivery.0))
                .update()
                .status(DeliveryStatus::Sent)
                .sent_at(now)
                .claimed_until(None::<Timestamp>)
                .last_error(None::<String>)
                .await?;
            AlertChannelRow::query()
                .filter(AlertChannelRow::id.is_in(channel_of(delivery)))
                .update()
                .last_sent_at(now)
                .await?;
            Ok(())
        })
        .await
        .map_err(models::db)
    }

    async fn delivery_failed(
        &self,
        delivery: AlertDeliveryId,
        error: &str,
        retry_at: Option<Timestamp>,
        now: Timestamp,
    ) -> StoreResult<()> {
        let postgres = self.pool.is_postgres();
        let error = error.to_owned();
        db::transaction(async move |_| {
            models::write_lock(postgres).await?;
            let status = if retry_at.is_some() { DeliveryStatus::Pending } else { DeliveryStatus::Failed };
            let mut update = AlertDeliveryRow::query()
                .filter(AlertDeliveryRow::id.eq(delivery.0))
                .update()
                .status(status)
                .last_error(error.clone())
                .claimed_until(None::<Timestamp>);
            if let Some(retry_at) = retry_at {
                update = update.next_attempt_at(retry_at);
            }
            update.await?;
            if retry_at.is_none() {
                AlertChannelRow::query()
                    .filter(AlertChannelRow::id.is_in(channel_of(delivery)))
                    .update()
                    .last_failed_at(now)
                    .last_error(error)
                    .await?;
            }
            Ok(())
        })
        .await
        .map_err(models::db)
    }

    async fn delivered_to(&self, event: ActivityEventId) -> StoreResult<Vec<ChannelKind>> {
        // Deleted channels too: what was sent stays sent.
        let channels = AlertDeliveryRow::query()
            .filter(AlertDeliveryRow::activity_event_id.eq(event))
            .filter(AlertDeliveryRow::status.ne(DeliveryStatus::Failed))
            .select_column(AlertDeliveryRow::alert_channel_id);
        AlertChannelRow::query()
            .filter(AlertChannelRow::id.is_in(channels))
            .distinct()
            .order_by(AlertChannelRow::kind)
            .pluck(AlertChannelRow::kind)
            .await
            .map_err(models::db)
    }

    async fn failed_deliveries(&self, pool: PoolId, limit: i64) -> StoreResult<Vec<Delivery>> {
        // Deleted channels too: their failures stay listed.
        let pool_channels =
            AlertChannelRow::query().filter(AlertChannelRow::pool_id.eq(pool)).select_column(AlertChannelRow::id);
        let rows = AlertDeliveryRow::query()
            .filter(AlertDeliveryRow::alert_channel_id.is_in(pool_channels))
            .filter(AlertDeliveryRow::status.eq(DeliveryStatus::Failed))
            .order_by(AlertDeliveryRow::id.desc())
            .limit(u64::try_from(limit).unwrap_or(0))
            .get()
            .await
            .map_err(models::db)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}

impl NotificationStore for SqliteStore {
    async fn notify(&self, users: &[UserId], new: NewNotification, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            for user in users {
                sqlx::query(
                    "INSERT INTO notifications (uuid, user_id, activity_event_id, title, body, link, tone, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(NotificationUuid::new())
                .bind(user)
                .bind(new.activity_event_id)
                .bind(&new.title)
                .bind(&new.body)
                .bind(&new.link)
                .bind(new.tone)
                .bind(Stamp(now))
                .execute(&mut *tx)
                .await
                .map_err(crate::db)?;
            }
            tx.commit().await.map_err(crate::db)
        })
    }

    async fn notifications(
        &self,
        user: UserId,
        before: Option<NotificationUuid>,
        limit: i64,
    ) -> StoreResult<Vec<Notification>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {NOTIFICATION} \
             FROM notifications \
             WHERE user_id = $1 AND (CAST($2 AS BIGINT) IS NULL OR id < (SELECT id FROM notifications WHERE uuid = $3)) \
             ORDER BY id DESC \
             LIMIT $4"
            )))
            .bind(user)
            .bind(before.map(|_| 1_i64))
            .bind(before)
            .bind(limit)
            .fetch_all(p)
            .await
            .map_err(crate::db)
        })
    }

    async fn unread_notifications(&self, user: UserId) -> StoreResult<i64> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = $1 AND read_at IS NULL")
                .bind(user)
                .fetch_one(p)
                .await
                .map_err(crate::db)
        })
    }

    async fn mark_read(&self, user: UserId, which: Option<NotificationUuid>, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query(
                "UPDATE notifications \
             SET read_at = $1 \
             WHERE user_id = $2 AND read_at IS NULL AND (CAST($3 AS BIGINT) IS NULL OR uuid = $4)",
            )
            .bind(now)
            .bind(user)
            .bind(which.map(|_| 1_i64))
            .bind(which)
            .execute(p)
            .await
            .map(drop)
            .map_err(crate::db)
        })
    }
}
