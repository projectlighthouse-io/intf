//! Log lines from agents: which sources a machine tails, and taking its batches in. A
//! machine may only write to its own sources, and only so many lines a minute
//! (`[agents] log_lines_per_minute`): the rest is dropped and counted, never queued.

use std::time::Instant;

use domain::{
    logs::{LogLevel, NewLogLine},
    machines::Machine,
    store::LogStore,
    time::Timestamp,
};

use crate::state::App;

/// A connection's allowance of log lines: a bucket of a minute's worth, refilled steadily.
pub struct Budget {
    per_minute: f64,
    tokens: f64,
    last: Instant,
}

impl Budget {
    /// A full bucket of `per_minute` lines.
    pub fn new(per_minute: u32) -> Self {
        let per_minute = f64::from(per_minute);
        Self { per_minute, tokens: per_minute, last: Instant::now() }
    }

    /// How many of `wanted` lines may be kept now.
    pub fn take(&mut self, wanted: usize) -> usize {
        let now = Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.last).as_secs_f64() * self.per_minute / 60.0).min(self.per_minute);
        self.last = now;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // tokens is 0..=per_minute
        let granted = (self.tokens.floor() as usize).min(wanted);
        #[allow(clippy::cast_precision_loss)] // a batch is at most 500 lines
        {
            self.tokens -= granted as f64;
        }
        granted
    }
}

/// The message telling `machine`'s agent what to tail: its enabled sources.
pub async fn sources_message(app: &App, machine: &Machine) -> proto::ServerMessage {
    let sources = app.store.log_sources(machine.id).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "log sources");
        Vec::new()
    });
    let sources = sources
        .into_iter()
        .filter(|s| s.enabled)
        .filter_map(|s| {
            Some(proto::LogSource {
                id: u64::try_from(s.id.0).ok()?,
                kind: match s.kind {
                    domain::logs::LogSourceKind::JournaldUnit => proto::LogKind::JournaldUnit,
                    domain::logs::LogSourceKind::File => proto::LogKind::File,
                },
                target: s.target,
            })
        })
        .collect();
    proto::ServerMessage::LogSources { sources }
}

fn level(l: proto::LogLevel) -> LogLevel {
    match l {
        proto::LogLevel::Debug => LogLevel::Debug,
        proto::LogLevel::Info => LogLevel::Info,
        proto::LogLevel::Notice => LogLevel::Notice,
        proto::LogLevel::Warning => LogLevel::Warning,
        proto::LogLevel::Error => LogLevel::Error,
        proto::LogLevel::Critical => LogLevel::Critical,
    }
}

/// Cut to `max` bytes on a character boundary.
fn cut(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// Keep `machine`'s batches: only for its own sources, within `budget`.
pub async fn ingest(app: &App, machine: &Machine, batches: Vec<proto::LogBatch>, budget: &mut Budget) {
    let sources = match app.store.log_sources(machine.id).await {
        Ok(s) => s,
        Err(e) => return tracing::error!(error = %e, "log sources"),
    };
    let now = Timestamp::now();
    for batch in batches.into_iter().take(proto::MAX_LOG_BATCH) {
        let Some(source) = sources.iter().find(|s| u64::try_from(s.id.0).ok() == Some(batch.source)) else {
            tracing::warn!(source = batch.source, "log lines for a source this machine doesn't have");
            continue;
        };
        let lines = batch.lines.len().min(proto::MAX_LOG_BATCH);
        let kept = budget.take(lines);
        let dropped = i64::try_from(batch.dropped)
            .unwrap_or(i64::MAX)
            .saturating_add(i64::try_from(batch.lines.len() - kept).unwrap_or(0));
        if dropped > 0 {
            tracing::debug!(source = batch.source, dropped, "log lines dropped");
        }
        let new: Vec<NewLogLine> = batch
            .lines
            .into_iter()
            .take(kept)
            .map(|l| NewLogLine {
                // A clock far off can't push lines out of every time range.
                logged_at: if (l.at - now.0).abs() > 86_400 { now } else { Timestamp(l.at) },
                level: level(l.level),
                message: cut(&l.message, proto::MAX_LOG_LINE),
            })
            .collect();
        let error = batch.error.map(|e| cut(&e, 500));
        if let Err(e) = app.store.append_logs(source.id, &new, dropped, error.as_deref()).await {
            tracing::error!(error = %e, "keeping log lines");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_grants_a_minutes_worth_then_refills() {
        let mut b = Budget::new(60);
        assert_eq!(b.take(100), 60);
        assert_eq!(b.take(10), 0);
        b.last -= std::time::Duration::from_secs(2);
        assert_eq!(b.take(10), 2, "one a second");
        assert_eq!(cut("héllo", 2), "h");
    }
}
