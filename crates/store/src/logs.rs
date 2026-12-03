use domain::{
    ids::{LogSourceId, LogSourceUuid, MachineId, PoolId},
    logs::{LogLine, LogQuery, LogSource, LogSourceKind, NewLogLine, fts5_query},
    store::{LogStore, StoreResult},
    time::{Stamp, Timestamp},
};

use crate::{BeginWrite, Pool, SqliteStore, db, one_row, unique};

/// Every column `LogSource` reads.
const SOURCE: &str = "id, uuid, machine_id, kind, target, enabled, dropped_lines, error, created_at";

impl LogStore for SqliteStore {
    async fn log_sources(&self, machine: MachineId) -> StoreResult<Vec<LogSource>> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {SOURCE} FROM log_sources WHERE machine_id = $1 ORDER BY id"
            )))
            .bind(machine)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }

    async fn create_log_source(
        &self,
        machine: MachineId,
        kind: LogSourceKind,
        target: &str,
        now: Timestamp,
    ) -> StoreResult<LogSource> {
        run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO log_sources (uuid, machine_id, kind, target, created_at) \
             VALUES ($1, $2, $3, $4, $5) \
             RETURNING {SOURCE}"
            )))
            .bind(LogSourceUuid::new())
            .bind(machine)
            .bind(kind)
            .bind(target)
            .bind(Stamp(now))
            .fetch_one(p)
            .await
            .map_err(|e| unique(e, &[("log_sources", "target")]))
        })
    }

    async fn delete_log_source(&self, source: LogSourceId) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            sqlx::query("DELETE FROM log_lines WHERE log_source_id = $1")
                .bind(source)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            let done = sqlx::query("DELETE FROM log_sources WHERE id = $1")
                .bind(source)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())?;
            tx.commit().await.map_err(db)
        })
    }

    async fn append_logs(
        &self,
        source: LogSourceId,
        lines: &[NewLogLine],
        dropped: i64,
        error: Option<&str>,
    ) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let mut tx = p.begin_write().await?;
            for l in lines {
                sqlx::query("INSERT INTO log_lines (log_source_id, logged_at, level, message) VALUES ($1, $2, $3, $4)")
                    .bind(source)
                    .bind(l.logged_at)
                    .bind(l.level)
                    .bind(&l.message)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
            sqlx::query(
                "UPDATE log_sources \
             SET dropped_lines = dropped_lines + $1, error = $2 \
             WHERE id = $3",
            )
            .bind(dropped.max(0))
            .bind(error)
            .bind(source)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }

    async fn logs(&self, machine: MachineId, q: &LogQuery) -> StoreResult<Vec<LogLine>> {
        // Level names are the enum's own, so they're safe to write into the query.
        let levels = q
            .min_level
            .map(|min| {
                let names: Vec<String> = min.and_above().into_iter().map(|l| format!("'{}'", l.as_str())).collect();
                format!(" AND l.level IN ({})", names.join(", "))
            })
            .unwrap_or_default();
        let search = match (&q.search, &self.pool) {
            (None, _) => None,
            (Some(s), Pool::Sqlite(_)) => fts5_query(s)
                .map(|m| (" AND l.id IN (SELECT rowid FROM log_lines_fts WHERE log_lines_fts MATCH $5)", m)),
            (Some(s), Pool::Postgres(_)) => Some(s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| (" AND l.message_tsv @@ PLAINTO_TSQUERY('simple', $5)", s.to_owned())),
        };
        let (clause, term) = search.map_or(("", None), |(c, t)| (c, Some(t)));
        let limit_at = if term.is_some() { 6 } else { 5 };
        let sql = format!(
            "SELECT l.id, l.log_source_id, l.logged_at, l.level, l.message \
             FROM log_lines l \
             JOIN log_sources s ON s.id = l.log_source_id \
             WHERE s.machine_id = $1 \
               AND (CAST($2 AS BIGINT) IS NULL OR l.log_source_id = $2) \
               AND (CAST($3 AS BIGINT) IS NULL OR l.logged_at >= $3) \
               AND (CAST($4 AS BIGINT) IS NULL OR l.id > $4){levels}{clause} \
             ORDER BY l.id DESC \
             LIMIT ${limit_at}"
        );
        run!(&self.pool, |p| {
            let mut query =
                sqlx::query_as(sqlx::AssertSqlSafe(&*sql)).bind(machine).bind(q.source).bind(q.since).bind(q.after);
            if let Some(t) = &term {
                query = query.bind(t);
            }
            query.bind(q.limit.clamp(1, 1000)).fetch_all(p).await.map_err(db)
        })
    }

    async fn prune_logs(&self, pool: PoolId, before: Timestamp) -> StoreResult<u64> {
        run!(&self.pool, |p| {
            let done = sqlx::query(
                "DELETE FROM log_lines \
             WHERE logged_at < $1 AND log_source_id IN (\
                 SELECT s.id \
                 FROM log_sources s \
                 JOIN machines m ON m.id = s.machine_id \
                 WHERE m.pool_id = $2)",
            )
            .bind(before)
            .bind(pool)
            .execute(p)
            .await
            .map_err(db)?;
            Ok(done.rows_affected())
        })
    }
}
