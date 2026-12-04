use domain::{
    ids::{LogSourceId, LogSourceUuid, MachineId, PoolId},
    logs::{LogLine, LogQuery, LogSource, LogSourceKind, NewLogLine, fts5_query},
    store::{LogStore, StoreResult},
    time::Timestamp,
};
use laravel::{
    db::{self, col},
    model::{Model, row},
};

use crate::{
    Pool, SqliteStore,
    models::{self, logs as l, machines as m},
    one_row,
};

impl LogStore for SqliteStore {
    async fn log_sources(&self, machine: MachineId) -> StoreResult<Vec<LogSource>> {
        self.in_app(async move {
            let sources = l::LogSource::query()
                .filter(l::LogSource::machine_id.eq(machine.0))
                .order_by(l::LogSource::id)
                .get()
                .await
                .map_err(models::db)?;
            Ok(sources.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn create_log_source(
        &self,
        machine: MachineId,
        kind: LogSourceKind,
        target: &str,
        now: Timestamp,
    ) -> StoreResult<LogSource> {
        self.in_app(async move {
            let source = l::LogSource::create()
                .uuid(LogSourceUuid::new())
                .machine_id(machine.0)
                .kind(kind)
                .target(target)
                .created_at(now.to_laravel())
                .await
                .map_err(|e| m::unique(e, &[("log_sources", "target")]))?;
            Ok(source.into())
        })
        .await
    }

    async fn delete_log_source(&self, source: LogSourceId) -> StoreResult<()> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            let done = db::transaction(async move |_| {
                models::write_lock(postgres).await?;
                l::LogLine::query().filter(l::LogLine::log_source_id.eq(source.0)).delete().await?;
                l::LogSource::query().filter(l::LogSource::id.eq(source.0)).delete().await
            })
            .await
            .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn append_logs(
        &self,
        source: LogSourceId,
        lines: &[NewLogLine],
        dropped: i64,
        error: Option<&str>,
    ) -> StoreResult<()> {
        self.in_app(async move {
            let postgres = self.pool.is_postgres();
            let rows: Vec<_> = lines
                .iter()
                .map(|line| {
                    row!(l::LogLine {
                        log_source_id: source.0,
                        logged_at: line.logged_at,
                        level: line.level,
                        message: line.message.clone(),
                    })
                })
                .collect();
            let error = error.map(ToOwned::to_owned);
            db::transaction(async move |_| {
                models::write_lock(postgres).await?;
                // One statement for the whole batch.
                l::LogLine::insert(rows).await?;
                l::LogSource::query()
                    .filter(l::LogSource::id.eq(source.0))
                    .update_values(db::values! { dropped_lines: col("dropped_lines") + dropped.max(0), error: error })
                    .await?;
                Ok(())
            })
            .await
            .map_err(models::db)
        })
        .await
    }

    async fn logs(&self, machine: MachineId, q: &LogQuery) -> StoreResult<Vec<LogLine>> {
        self.in_app(async move {
            let search = match (&q.search, &self.pool) {
                (None, _) => None,
                (Some(s), Pool::Sqlite(_)) => fts5_query(s).map(|term| {
                    db::raw!("log_lines.id IN (SELECT rowid FROM log_lines_fts WHERE log_lines_fts MATCH {term})")
                }),
                (Some(s), Pool::Postgres(_)) => Some(s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|term| db::raw!("log_lines.message_tsv @@ PLAINTO_TSQUERY('simple', {term})")),
            };
            let lines = l::LogLine::query()
                .join(l::LogSource::META.table, l::LogSource::id.eq(l::LogLine::log_source_id))
                .filter(l::LogSource::machine_id.eq(machine.0))
                .filter(q.source.map(|s| l::LogLine::log_source_id.eq(s.0)))
                .filter(q.since.map(|t| l::LogLine::logged_at.ge(t)))
                .filter(q.after.map(|a| l::LogLine::id.gt(a.0)))
                .filter(q.min_level.map(|min| l::LogLine::level.is_in(min.and_above())))
                .filter(search)
                .order_by(l::LogLine::id.desc())
                .limit(u64::try_from(q.limit.clamp(1, 1000)).unwrap_or(1))
                .get()
                .await
                .map_err(models::db)?;
            Ok(lines.into_iter().map(Into::into).collect())
        })
        .await
    }

    async fn prune_logs(&self, pool: PoolId, before: Timestamp) -> StoreResult<u64> {
        self.in_app(async move {
            let sources = l::LogSource::query()
                .join(m::Machine::META.table, m::Machine::id.eq(l::LogSource::machine_id))
                .filter(m::Machine::pool_id.eq(pool))
                .select_column(l::LogSource::id);
            l::LogLine::query()
                .filter(l::LogLine::logged_at.lt(before) & l::LogLine::log_source_id.is_in(sources))
                .delete()
                .await
                .map_err(models::db)
        })
        .await
    }
}
