use domain::{
    alerts::{
        AlertChannel, AlertKind, AlertRule, ChannelKind, Delivery, NewDelivery, NewNotification, Notification,
        RuleDefaults, RuleSettings,
    },
    ids::{
        ActivityEventId, AlertChannelId, AlertChannelUuid, AlertDeliveryId, AlertDeliveryUuid, AlertRuleId, MachineId,
        NotificationUuid, PoolId, UserId,
    },
    store::{AlertStore, NewChannel, NotificationStore, StoreResult},
    time::{Stamp, Timestamp},
};

use crate::{BeginWrite, Pool, SqliteStore, db, one_row};

/// Every column `AlertChannel` reads.
const CHANNEL: &str = "id, uuid, pool_id, kind, name, config, last_sent_at, last_failed_at, last_error, created_at";

/// Every column `Delivery` reads.
const DELIVERY: &str = "id, uuid, alert_channel_id, machine_id, event, title, body, link, status, attempts, \
                        last_error, created_at, sent_at";

/// Every column `Notification` reads.
const NOTIFICATION: &str = "id, uuid, title, body, link, tone, read_at, created_at";

/// An `alert_rules` row, before its channels are added.
#[derive(sqlx::FromRow)]
struct RuleRow {
    id: AlertRuleId,
    pool_id: PoolId,
    kind: AlertKind,
    enabled: bool,
    threshold_pct: Option<f64>,
    for_secs: i64,
}

impl AlertStore for SqliteStore {
    async fn alert_channel_by_id(&self, channel: AlertChannelId) -> StoreResult<Option<(AlertChannel, bool)>> {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            channel: AlertChannel,
            deleted: bool,
        }
        let row: Option<Row> = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {CHANNEL}, deleted_at IS NOT NULL AS deleted \
             FROM alert_channels \
             WHERE id = $1"
            )))
            .bind(channel)
            .fetch_optional(p)
            .await
            .map_err(db)
        })?;
        Ok(row.map(|r| (r.channel, r.deleted)))
    }

    async fn alert_channels(&self, pool: PoolId) -> StoreResult<Vec<AlertChannel>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {CHANNEL} \
             FROM alert_channels \
             WHERE pool_id = $1 AND deleted_at IS NULL \
             ORDER BY id"
            )))
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn alert_channel(&self, pool: PoolId, uuid: AlertChannelUuid) -> StoreResult<AlertChannel> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {CHANNEL} \
             FROM alert_channels \
             WHERE uuid = $1 AND pool_id = $2 AND deleted_at IS NULL"
            )))
            .bind(uuid)
            .bind(pool)
            .fetch_one(p)
            .await
            .map_err(db)
        })
    }

    async fn create_alert_channel(&self, new: NewChannel, now: Timestamp) -> StoreResult<AlertChannel> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO alert_channels (uuid, pool_id, kind, name, config, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             RETURNING {CHANNEL}"
            )))
            .bind(AlertChannelUuid::new())
            .bind(new.pool_id)
            .bind(new.kind)
            .bind(&new.name)
            .bind(&new.config)
            .bind(new.created_by)
            .bind(Stamp(now))
            .fetch_one(p)
            .await
            .map_err(db)
        })
    }

    async fn delete_alert_channel(&self, channel: AlertChannelId, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let done = sqlx::query("UPDATE alert_channels SET deleted_at = $1 WHERE id = $2 AND deleted_at IS NULL")
                .bind(now)
                .bind(channel)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())?;
            sqlx::query("DELETE FROM alert_rule_channels WHERE alert_channel_id = $1")
                .bind(channel)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }

    async fn alert_rules(
        &self,
        pool: PoolId,
        defaults: fn(AlertKind) -> RuleDefaults,
        now: Timestamp,
    ) -> StoreResult<Vec<AlertRule>> {
        let (rows, links): (Vec<RuleRow>, Vec<(AlertRuleId, AlertChannelId)>) = run!(&self.pool, |p| {
            for kind in AlertKind::ALL {
                let d = defaults(kind);
                sqlx::query(
                    "INSERT INTO alert_rules (pool_id, kind, enabled, threshold_pct, for_secs, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (pool_id, kind) DO NOTHING",
                )
                .bind(pool)
                .bind(kind)
                .bind(d.enabled)
                .bind(d.threshold_pct)
                .bind(d.for_secs)
                .bind(Stamp(now))
                .execute(p)
                .await
                .map_err(db)?;
            }
            let rows = sqlx::query_as(
                "SELECT id, pool_id, kind, enabled, threshold_pct, for_secs \
             FROM alert_rules \
             WHERE pool_id = $1",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)?;
            let links = sqlx::query_as(
                "SELECT rc.alert_rule_id, rc.alert_channel_id \
             FROM alert_rule_channels rc \
             JOIN alert_rules r ON r.id = rc.alert_rule_id \
             WHERE r.pool_id = $1 \
             ORDER BY rc.alert_channel_id",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)?;
            Ok::<_, domain::store::StoreError>((rows, links))
        })?;
        let mut rules: Vec<AlertRule> = rows
            .into_iter()
            .map(|r| AlertRule {
                id: r.id,
                pool_id: r.pool_id,
                kind: r.kind,
                enabled: r.enabled,
                threshold_pct: r.threshold_pct,
                for_secs: r.for_secs,
                channels: links.iter().filter(|(rule, _)| *rule == r.id).map(|(_, c)| *c).collect(),
            })
            .collect();
        rules.sort_by_key(|r| AlertKind::ALL.iter().position(|k| *k == r.kind));
        Ok(rules)
    }

    async fn save_alert_rule(&self, rule: AlertRuleId, s: RuleSettings, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let done = sqlx::query(
                "UPDATE alert_rules \
             SET enabled = $1, threshold_pct = $2, for_secs = $3, updated_at = $4 \
             WHERE id = $5",
            )
            .bind(s.enabled)
            .bind(s.threshold_pct)
            .bind(s.for_secs)
            .bind(Stamp(now))
            .bind(rule)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            one_row(done.rows_affected())?;
            sqlx::query("DELETE FROM alert_rule_channels WHERE alert_rule_id = $1")
                .bind(rule)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            for channel in &s.channels {
                sqlx::query("INSERT INTO alert_rule_channels (alert_rule_id, alert_channel_id) VALUES ($1, $2)")
                    .bind(rule)
                    .bind(channel)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
            tx.commit().await.map_err(db)
        })
    }

    async fn open_alert(&self, rule: AlertRuleId, machine: MachineId, now: Timestamp) -> StoreResult<bool> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "INSERT INTO alert_states (alert_rule_id, machine_id, opened_at) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (alert_rule_id, machine_id) WHERE closed_at IS NULL DO NOTHING",
            )
            .bind(rule)
            .bind(machine)
            .bind(now)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected() == 1)
        })
    }

    async fn close_alert(&self, rule: AlertRuleId, machine: MachineId, now: Timestamp) -> StoreResult<bool> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "UPDATE alert_states \
             SET closed_at = $1 \
             WHERE alert_rule_id = $2 AND machine_id = $3 AND closed_at IS NULL",
            )
            .bind(now)
            .bind(rule)
            .bind(machine)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected() == 1)
        })
    }

    async fn open_alerts(&self, pool: PoolId) -> StoreResult<Vec<(AlertRuleId, MachineId, Timestamp)>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT s.alert_rule_id, s.machine_id, s.opened_at \
             FROM alert_states s \
             JOIN alert_rules r ON r.id = s.alert_rule_id \
             WHERE r.pool_id = $1 AND s.closed_at IS NULL",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn enqueue_delivery(&self, new: NewDelivery, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query(
                "INSERT INTO alert_deliveries (uuid, alert_channel_id, machine_id, activity_event_id, event, title, \
                 body, link, next_attempt_at, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(AlertDeliveryUuid::new())
            .bind(new.channel_id)
            .bind(new.machine_id)
            .bind(new.activity_event_id)
            .bind(new.event)
            .bind(&new.title)
            .bind(&new.body)
            .bind(&new.link)
            .bind(now)
            .bind(Stamp(now))
            .execute(p)
            .await
            .map(drop)
            .map_err(db)
        })
    }

    async fn claim_deliveries(&self, now: Timestamp, hold: i64, limit: i64) -> StoreResult<Vec<Delivery>> {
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
                .map_err(db)
        })
    }

    async fn delivery_sent(&self, delivery: AlertDeliveryId, now: Timestamp) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            sqlx::query(
                "UPDATE alert_deliveries \
             SET status = 'sent', sent_at = $1, claimed_until = NULL, last_error = NULL \
             WHERE id = $2",
            )
            .bind(now)
            .bind(delivery)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            sqlx::query(
                "UPDATE alert_channels \
             SET last_sent_at = $1 \
             WHERE id = (SELECT alert_channel_id FROM alert_deliveries WHERE id = $2)",
            )
            .bind(now)
            .bind(delivery)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }

    async fn delivery_failed(
        &self,
        delivery: AlertDeliveryId,
        error: &str,
        retry_at: Option<Timestamp>,
        now: Timestamp,
    ) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            let status = if retry_at.is_some() { "pending" } else { "failed" };
            sqlx::query(
                "UPDATE alert_deliveries \
             SET status = $1, last_error = $2, next_attempt_at = COALESCE($3, next_attempt_at), claimed_until = NULL \
             WHERE id = $4",
            )
            .bind(status)
            .bind(error)
            .bind(retry_at)
            .bind(delivery)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            if retry_at.is_none() {
                sqlx::query(
                    "UPDATE alert_channels \
                 SET last_failed_at = $1, last_error = $2 \
                 WHERE id = (SELECT alert_channel_id FROM alert_deliveries WHERE id = $3)",
                )
                .bind(now)
                .bind(error)
                .bind(delivery)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            }
            tx.commit().await.map_err(db)
        })
    }

    async fn delivered_to(&self, event: ActivityEventId) -> StoreResult<Vec<ChannelKind>> {
        run!(&self.pool, |p| {
            sqlx::query_scalar(
                "SELECT DISTINCT c.kind \
             FROM alert_deliveries d \
             JOIN alert_channels c ON c.id = d.alert_channel_id \
             WHERE d.activity_event_id = $1 AND d.status <> 'failed' \
             ORDER BY c.kind",
            )
            .bind(event)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn failed_deliveries(&self, pool: PoolId, limit: i64) -> StoreResult<Vec<Delivery>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT d.id, d.uuid, d.alert_channel_id, d.machine_id, d.event, d.title, d.body, d.link, d.status, \
                 d.attempts, d.last_error, d.created_at, d.sent_at \
             FROM alert_deliveries d \
             JOIN alert_channels c ON c.id = d.alert_channel_id \
             WHERE c.pool_id = $1 AND d.status = 'failed' \
             ORDER BY d.id DESC \
             LIMIT $2",
            )
            .bind(pool)
            .bind(limit)
            .fetch_all(p)
            .await
            .map_err(db)
        })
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
                .map_err(db)?;
            }
            tx.commit().await.map_err(db)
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
            .map_err(db)
        })
    }

    async fn unread_notifications(&self, user: UserId) -> StoreResult<i64> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = $1 AND read_at IS NULL")
                .bind(user)
                .fetch_one(p)
                .await
                .map_err(db)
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
            .map_err(db)
        })
    }
}
