//! Logs a machine ships: its sources (a journald unit, a file) and their lines.

use serde::{Deserialize, Serialize};

use crate::{
    ids::{LogLineId, LogSourceId, LogSourceUuid, MachineId},
    time::Timestamp,
};

/// Where lines come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, laravel::Enum, Serialize, Deserialize, ts_rs::TS)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "logs.ts")]
pub enum LogSourceKind {
    /// A systemd unit's journal (Linux).
    JournaldUnit,
    /// A text file the agent allows.
    File,
}

/// How serious a line is, lowest first.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    sqlx::Type,
    laravel::Enum,
    Serialize,
    Deserialize,
    ts_rs::TS,
)]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "logs.ts")]
pub enum LogLevel {
    /// Debug.
    Debug,
    /// Info.
    Info,
    /// Notice.
    Notice,
    /// Warning.
    Warning,
    /// Error.
    Error,
    /// Critical, alert or emergency.
    Critical,
}

impl LogLevel {
    /// Every level, lowest first.
    pub const ALL: [Self; 6] = [Self::Debug, Self::Info, Self::Notice, Self::Warning, Self::Error, Self::Critical];

    /// The stored and serialized name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Notice => "notice",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Critical => "critical",
        }
    }

    /// This level and every one above it, for "warnings and worse".
    pub fn and_above(self) -> Vec<Self> {
        Self::ALL.into_iter().filter(|l| *l >= self).collect()
    }
}

impl std::str::FromStr for LogLevel {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        Self::ALL.into_iter().find(|l| l.as_str() == s).ok_or(())
    }
}

/// A source picked for a machine.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LogSource {
    /// Internal id; also what the agent tags its lines with.
    pub id: LogSourceId,
    /// Public id.
    pub uuid: LogSourceUuid,
    /// Its machine.
    pub machine_id: MachineId,
    /// Journal or file.
    pub kind: LogSourceKind,
    /// The unit or path.
    pub target: String,
    /// Off sources ship nothing.
    pub enabled: bool,
    /// Lines dropped so far.
    pub dropped_lines: i64,
    /// Why the agent can't read it.
    pub error: Option<String>,
    /// Added.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
}

/// A line to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLogLine {
    /// When it was logged.
    pub logged_at: Timestamp,
    /// How serious.
    pub level: LogLevel,
    /// The text.
    pub message: String,
}

/// A kept line.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LogLine {
    /// Internal id; grows with arrival, so it's the tail's cursor.
    pub id: LogLineId,
    /// Its source.
    #[sqlx(rename = "log_source_id")]
    pub source_id: LogSourceId,
    /// When it was logged.
    pub logged_at: Timestamp,
    /// How serious.
    pub level: LogLevel,
    /// The text.
    pub message: String,
}

/// Which lines to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogQuery {
    /// One source, or all of the machine's.
    pub source: Option<LogSourceId>,
    /// This level and above.
    pub min_level: Option<LogLevel>,
    /// Logged at or after.
    pub since: Option<Timestamp>,
    /// Words that must all appear.
    pub search: Option<String>,
    /// Only lines that arrived after this one (a live tail).
    pub after: Option<LogLineId>,
    /// At most this many, newest first.
    pub limit: i64,
}

/// Words for a full-text search, each quoted for FTS5 so punctuation in them can't be read
/// as query syntax. At most 8 words.
pub fn fts5_query(search: &str) -> Option<String> {
    let words: Vec<String> =
        search.split_whitespace().take(8).map(|w| format!("\"{}\"", w.replace('"', "\"\""))).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_order_and_parse() {
        assert_eq!(LogLevel::Warning.and_above(), [LogLevel::Warning, LogLevel::Error, LogLevel::Critical]);
        assert_eq!("error".parse(), Ok(LogLevel::Error));
        assert!("loud".parse::<LogLevel>().is_err());
    }

    #[test]
    fn search_words_are_quoted() {
        assert_eq!(fts5_query(r#"  502 "bad gateway OR x"#).as_deref(), Some(r#""502" """bad" "gateway" "OR" "x""#));
        assert_eq!(fts5_query("   "), None);
    }
}
