//! A machine's logs on its page: the sources it ships (owners and admins add and remove
//! them) and its lines, filtered by source, level, time and words. A live tail is the page
//! asking again for `logs` every few seconds.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use domain::{
    ids::LogSourceUuid,
    logs::{LogLevel, LogQuery, LogSourceKind},
    machines::Machine,
    store::{LogStore, StoreError},
    time::{Rfc3339, Timestamp},
};
use serde::{Deserialize, Serialize};

use super::{invalid, server_error};
use crate::{access::MachineAccess, state::App};

use super::Result;

/// Lines shown at once.
const SHOWN: i64 = 200;

/// How far back to look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "logs.ts", rename = "LogSince")]
pub enum Since {
    /// 15 minutes.
    #[serde(rename = "15m")]
    Quarter,
    /// An hour.
    #[default]
    #[serde(rename = "1h")]
    Hour,
    /// A day.
    #[serde(rename = "24h")]
    Day,
    /// A week.
    #[serde(rename = "7d")]
    Week,
}

impl Since {
    fn secs(self) -> i64 {
        match self {
            Self::Quarter => 900,
            Self::Hour => 3600,
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
        }
    }
}

/// The filters, from the machine page's query (`log_…`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, ts_rs::TS)]
#[ts(export, export_to = "logs.ts", rename = "LogFilters")]
pub struct Filters {
    /// Words that must all appear.
    #[serde(default, rename = "log_q")]
    #[ts(rename = "log_q")]
    pub q: Option<String>,
    /// This level and above.
    #[serde(default, rename = "log_level")]
    #[ts(rename = "log_level")]
    pub level: Option<LogLevel>,
    /// How far back.
    #[serde(default, rename = "log_since")]
    #[ts(rename = "log_since")]
    pub since: Since,
    /// One source.
    #[serde(default, rename = "log_source")]
    #[ts(rename = "log_source")]
    pub source: Option<LogSourceUuid>,
}

/// A source as the page shows it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "logs.ts")]
pub struct SourceView {
    uuid: LogSourceUuid,
    kind: LogSourceKind,
    target: String,
    dropped: i64,
    error: Option<String>,
}

/// A line as the page shows it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "logs.ts")]
pub struct LineView {
    id: i64,
    at: Rfc3339,
    level: LogLevel,
    /// The source's unit or path.
    source: String,
    message: String,
}

/// The machine page's `logs`.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "logs.ts")]
pub struct LogsView {
    sources: Vec<SourceView>,
    /// Newest first.
    lines: Vec<LineView>,
    filters: Filters,
    /// How long the pool keeps lines.
    retention_days: i32,
}

/// `machine`'s logs under `filters`.
pub async fn view(
    app: &App,
    machine: &Machine,
    retention_days: i32,
    filters: Filters,
) -> std::result::Result<LogsView, StoreError> {
    let sources = app.store.log_sources(machine.id).await?;
    let source = filters.source.and_then(|u| sources.iter().find(|s| s.uuid == u)).map(|s| s.id);
    let q = LogQuery {
        source,
        min_level: filters.level,
        since: Some(Timestamp(Timestamp::now().0 - filters.since.secs())),
        search: filters.q.clone().filter(|q| !q.trim().is_empty()),
        after: None,
        limit: SHOWN,
    };
    let lines = app
        .store
        .logs(machine.id, &q)
        .await?
        .into_iter()
        .map(|l| LineView {
            id: l.id.0,
            at: Rfc3339(l.logged_at),
            level: l.level,
            source: sources.iter().find(|s| s.id == l.source_id).map(|s| s.target.clone()).unwrap_or_default(),
            message: l.message,
        })
        .collect();
    let sources = sources
        .into_iter()
        .map(|s| SourceView { uuid: s.uuid, kind: s.kind, target: s.target, dropped: s.dropped_lines, error: s.error })
        .collect();
    Ok(LogsView { sources, lines, filters, retention_days })
}

/// `POST …/log-sources`.
#[derive(Deserialize)]
pub struct NewSource {
    kind: LogSourceKind,
    target: String,
}

fn here(access: &MachineAccess) -> String {
    format!("/pools/{}/machines/{}", access.pool.pool.uuid, access.machine.uuid)
}

fn manages(access: &MachineAccess) -> Result<()> {
    if access.pool.role.manages_pools() { Ok(()) } else { Err(super::forbidden()) }
}

/// Tell the machine's agent its new list of sources.
async fn push(app: &App, machine: &Machine) {
    let msg = crate::agents::logs::sources_message(app, machine).await;
    app.agents.send(machine.id, msg).await;
}

/// `POST /pools/{pool}/machines/{machine}/log-sources`. Owners and admins. The agent
/// checks a file path against its own allowed directories too; this only refuses what
/// can't be a unit or a path.
pub async fn store(cx: crate::edge::Intf, access: MachineAccess, Json(input): Json<NewSource>) -> Result<Redirect> {
    manages(&access)?;
    let target = input.target.trim();
    let ok = match input.kind {
        LogSourceKind::JournaldUnit => proto::is_unit_name(target),
        LogSourceKind::File => {
            target.len() <= 255 && target.starts_with('/') && !target.split('/').any(|part| part == "..")
        }
    };
    if !ok {
        let message = match input.kind {
            LogSourceKind::JournaldUnit => "Use a unit name such as nginx.service.",
            LogSourceKind::File => "Use an absolute path such as /var/log/nginx/error.log.",
        };
        return Err(invalid("target", message));
    }
    let m = &access.machine;
    match cx.store.create_log_source(m.id, input.kind, target, Timestamp::now()).await {
        Ok(s) => tracing::info!(source = %s.uuid, target = %s.target, "log source added"),
        Err(StoreError::Taken(_)) => return Err(invalid("target", "This machine already ships that.")),
        Err(e) => return Err(server_error(e)),
    }
    push(&cx, m).await;
    Ok(super::to(here(&access)))
}

/// `{source}` in the path.
#[derive(Deserialize)]
pub struct SourcePath {
    source: LogSourceUuid,
}

/// `DELETE …/log-sources/{source}`. Owners and admins. Its lines go too.
pub async fn destroy(
    cx: crate::edge::Intf,
    access: MachineAccess,
    Params(SourcePath { source }): Params<SourcePath>,
) -> Result<Redirect> {
    manages(&access)?;
    let m = &access.machine;
    let sources = cx.store.log_sources(m.id).await.map_err(server_error)?;
    let s = sources.iter().find(|s| s.uuid == source).ok_or_else(|| super::not_found())?;
    cx.store.delete_log_source(s.id).await.map_err(server_error)?;
    tracing::info!(source = %s.uuid, "log source removed");
    push(&cx, m).await;
    Ok(super::to(here(&access)))
}
