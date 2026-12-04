//! `log_sources` and `log_lines`: what each machine ships, and the lines.

use domain::{
    ids::{LogLineId, LogSourceId, LogSourceUuid, MachineId},
    logs::{LogLevel, LogSourceKind},
    time::Timestamp,
};
use laravel::model::{BelongsTo, model};

/// A journald unit or file a machine ships lines from.
#[model(table = "log_sources")]
pub(crate) struct LogSource {
    pub id: i64,
    pub uuid: LogSourceUuid,
    pub machine_id: i64,
    pub kind: LogSourceKind,
    pub target: String,
    #[default]
    pub enabled: bool,
    #[default]
    pub dropped_lines: i64,
    pub error: Option<String>,
    pub created_at: laravel::time::Timestamp,
}

/// One log line. On Postgres the table also has `message_tsv`, generated from `message`,
/// which the model never reads.
#[model(table = "log_lines")]
pub(crate) struct LogLine {
    pub id: i64,
    pub log_source_id: i64,
    pub logged_at: Timestamp,
    pub level: LogLevel,
    pub message: String,
    #[belongs_to]
    pub log_source: BelongsTo<LogSource>,
}

impl From<LogSource> for domain::logs::LogSource {
    fn from(s: LogSource) -> Self {
        Self {
            id: LogSourceId(s.id),
            uuid: s.uuid,
            machine_id: MachineId(s.machine_id),
            kind: s.kind,
            target: s.target,
            enabled: s.enabled,
            dropped_lines: s.dropped_lines,
            error: s.error,
            created_at: s.created_at.into(),
        }
    }
}

impl From<LogLine> for domain::logs::LogLine {
    fn from(l: LogLine) -> Self {
        Self {
            id: LogLineId(l.id),
            source_id: LogSourceId(l.log_source_id),
            logged_at: l.logged_at,
            level: l.level,
            message: l.message,
        }
    }
}
