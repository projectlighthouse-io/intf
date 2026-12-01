//! Log shipping. The panel says which logs to tail ([`proto::LogSource`]); one task per
//! source reads new lines into a shared, bounded spool, and the connection takes batches
//! from it. The spool outlives connections, so lines logged while the panel is away are
//! sent when it's back. When the spool is full new lines are dropped and counted, never
//! queued without bound.
//!
//! - journald units (Linux): `journalctl --follow --output=json --unit=…`.
//! - files: polled every second from the end, following truncation and rotation; only
//!   paths under the allowed directories (`INTF_LOG_PATHS`), symlinks resolved first.
//! - `fake` driver: a line every 100 ms, touching nothing.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use proto::{LogBatch, LogEntry, LogKind, LogLevel, LogSource, MAX_LOG_BATCH, MAX_LOG_LINE};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, BufReader},
    task::JoinHandle,
};

use crate::host::Mode;

/// Lines held while the panel is away or slow: ~20 MB at the longest lines.
pub const SPOOL: usize = 5_000;

/// Directories files may be read from when `INTF_LOG_PATHS` isn't set.
pub fn default_paths() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        ["/var/log", "/Library/Logs", "/opt/homebrew/var/log", "/usr/local/var/log"].map(PathBuf::from).to_vec()
    } else {
        vec![PathBuf::from("/var/log")]
    }
}

#[derive(Default)]
struct Spool {
    lines: VecDeque<(u64, LogEntry)>,
    dropped: HashMap<u64, u64>,
    /// Each source's current error.
    errors: HashMap<u64, Option<String>>,
    /// Sources whose error changed since the last batch.
    changed: std::collections::HashSet<u64>,
}

/// The tailing tasks and their spool. Cheap to clone.
#[derive(Clone)]
pub struct Shipper {
    mode: Mode,
    allowed: Arc<Vec<PathBuf>>,
    spool: Arc<Mutex<Spool>>,
    tasks: Arc<Mutex<HashMap<LogSource, JoinHandle<()>>>>,
}

impl Shipper {
    /// A shipper that acts for real (`Mode::System`) or fakes lines, reading files only
    /// under `allowed`.
    pub fn new(mode: Mode, allowed: Vec<PathBuf>) -> Self {
        Self { mode, allowed: Arc::new(allowed), spool: Arc::default(), tasks: Arc::default() }
    }

    fn spool(&self) -> std::sync::MutexGuard<'_, Spool> {
        self.spool.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tail exactly `sources`: start the new ones, stop the ones no longer listed.
    pub fn apply(&self, sources: &[LogSource]) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.retain(|s, task| {
            let keep = sources.contains(s);
            if !keep {
                task.abort();
            }
            keep
        });
        for s in sources {
            if !tasks.contains_key(s) {
                tracing::info!(source = s.id, target = %s.target, "tailing a log");
                let me = self.clone();
                let source = s.clone();
                tasks.insert(s.clone(), tokio::spawn(async move { me.tail(source).await }));
            }
        }
    }

    /// Stop everything (the machine was removed).
    pub fn stop(&self) {
        self.apply(&[]);
    }

    /// Keep a line, or count it dropped when the spool is full.
    fn push(&self, source: u64, entry: LogEntry) {
        let mut spool = self.spool();
        if spool.lines.len() >= SPOOL {
            *spool.dropped.entry(source).or_default() += 1;
        } else {
            spool.lines.push_back((source, entry));
        }
    }

    fn set_error(&self, source: u64, error: Option<String>) {
        let mut spool = self.spool();
        if spool.errors.get(&source) != Some(&error) {
            spool.errors.insert(source, error);
            spool.changed.insert(source);
        }
    }

    /// Up to [`MAX_LOG_BATCH`] lines grouped by source, plus drop counts and errors, taken
    /// out of the spool. `None` when there's nothing new to say.
    pub fn take(&self) -> Option<Vec<LogBatch>> {
        let mut spool = self.spool();
        let n = spool.lines.len().min(MAX_LOG_BATCH);
        let mut by_source: Vec<LogBatch> = Vec::new();
        let batch_of = |batches: &mut Vec<LogBatch>, id: u64| -> usize {
            batches.iter().position(|b| b.source == id).unwrap_or_else(|| {
                batches.push(LogBatch { source: id, lines: Vec::new(), dropped: 0, error: None });
                batches.len() - 1
            })
        };
        for (id, entry) in spool.lines.drain(..n).collect::<Vec<_>>() {
            let i = batch_of(&mut by_source, id);
            by_source[i].lines.push(entry);
        }
        for (id, dropped) in std::mem::take(&mut spool.dropped) {
            let i = batch_of(&mut by_source, id);
            by_source[i].dropped = dropped;
        }
        // A changed error is sent even without lines; every batch says its source's error.
        for id in std::mem::take(&mut spool.changed) {
            batch_of(&mut by_source, id);
        }
        for b in &mut by_source {
            b.error = spool.errors.get(&b.source).cloned().flatten();
        }
        (!by_source.is_empty()).then_some(by_source)
    }

    async fn tail(self, source: LogSource) {
        match (self.mode, source.kind) {
            (Mode::Fake, _) => self.fake(source.id, &source.target).await,
            (Mode::System, LogKind::JournaldUnit) => self.journald(source.id, &source.target).await,
            (Mode::System, LogKind::File) => self.file(source.id, &source.target).await,
        }
    }

    async fn fake(&self, id: u64, target: &str) {
        let mut every = tokio::time::interval(Duration::from_millis(100));
        for n in 0u64.. {
            every.tick().await;
            let level = if n % 5 == 4 { LogLevel::Warning } else { LogLevel::Info };
            self.push(id, LogEntry { at: unix_now(), level, message: format!("{target}: fake line {n}") });
        }
    }

    async fn journald(&self, id: u64, unit: &str) {
        if !is_unit_name(unit) {
            return self.set_error(id, Some(format!("`{unit}` isn't a systemd unit name")));
        }
        loop {
            let child = tokio::process::Command::new("journalctl")
                .args(["--follow", "--lines=0", "--output=json", "--unit", unit])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn();
            match child {
                Err(e) => self.set_error(id, Some(format!("can't run journalctl: {e}"))),
                Ok(mut child) => {
                    self.set_error(id, None);
                    if let Some(out) = child.stdout.take() {
                        let mut lines = BufReader::new(out).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if let Some(entry) = journal_entry(&line) {
                                self.push(id, entry);
                            }
                        }
                    }
                    let _ = child.wait().await;
                    self.set_error(id, Some("journalctl stopped; restarting".into()));
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    async fn file(&self, id: u64, target: &str) {
        let path = match allowed_path(Path::new(target), &self.allowed) {
            Ok(p) => p,
            Err(e) => return self.set_error(id, Some(e)),
        };
        // Start at the end: only lines written from now on are shipped.
        let mut pos = tokio::fs::metadata(&path).await.map_or(0, |m| m.len());
        let mut file_id = file_identity(&path).await;
        let mut partial = String::new();
        let mut every = tokio::time::interval(Duration::from_secs(1));
        loop {
            every.tick().await;
            let meta = match tokio::fs::metadata(&path).await {
                Ok(m) => m,
                Err(e) => {
                    self.set_error(id, Some(format!("can't read {}: {e}", path.display())));
                    continue;
                }
            };
            self.set_error(id, None);
            let now_id = file_identity(&path).await;
            // Rotated (a new file) or truncated: read the new one from the start.
            if now_id != file_id || meta.len() < pos {
                pos = 0;
                file_id = now_id;
                partial.clear();
            }
            if meta.len() == pos {
                continue;
            }
            let Ok(mut f) = tokio::fs::File::open(&path).await else { continue };
            if f.seek(std::io::SeekFrom::Start(pos)).await.is_err() {
                continue;
            }
            // At most 1 MB a second per file; the rest waits for the next pass.
            let mut buf = Vec::new();
            let Ok(read) = (&mut f).take(1 << 20).read_to_end(&mut buf).await else { continue };
            pos += read as u64;
            partial.push_str(&String::from_utf8_lossy(&buf));
            while let Some(end) = partial.find('\n') {
                let line: String = partial.drain(..=end).collect();
                let line = line.trim_end_matches(['\n', '\r']);
                if !line.is_empty() {
                    self.push(id, LogEntry { at: unix_now(), level: guess_level(line), message: cut(line) });
                }
            }
        }
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Cut to [`MAX_LOG_LINE`] bytes on a character boundary.
fn cut(s: &str) -> String {
    if s.len() <= MAX_LOG_LINE {
        return s.to_owned();
    }
    let mut end = MAX_LOG_LINE;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

pub use proto::is_unit_name;

/// `path` if it's absolute, has no `..`, and (symlinks resolved) sits under one of `allowed`.
pub fn allowed_path(path: &Path, allowed: &[PathBuf]) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("{} must be an absolute path without `..`", path.display()));
    }
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let under = |p: &Path| {
        allowed.iter().any(|dir| {
            let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            p.starts_with(&dir)
        })
    };
    if under(&real) {
        Ok(real)
    } else {
        let dirs: Vec<String> = allowed.iter().map(|d| d.display().to_string()).collect();
        Err(format!(
            "{} isn't under an allowed directory ({}); set INTF_LOG_PATHS on the machine",
            path.display(),
            dirs.join(", ")
        ))
    }
}

/// What tells one file from its rotated successor: its inode on Unix.
async fn file_identity(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        tokio::fs::metadata(path).await.ok().map(|m| m.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// A plain text line's level, guessed from its words.
pub fn guess_level(line: &str) -> LogLevel {
    let l = line.to_ascii_lowercase();
    if ["crit", "fatal", "panic", "emerg", "alert"].iter().any(|w| l.contains(w)) {
        LogLevel::Critical
    } else if l.contains("error") || l.contains(" err ") || l.contains("[err]") {
        LogLevel::Error
    } else if l.contains("warn") {
        LogLevel::Warning
    } else if l.contains("notice") {
        LogLevel::Notice
    } else if l.contains("debug") || l.contains("trace") {
        LogLevel::Debug
    } else {
        LogLevel::Info
    }
}

/// One `journalctl --output=json` line.
fn journal_entry(line: &str) -> Option<LogEntry> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let message = match &v["MESSAGE"] {
        serde_json::Value::String(s) => s.clone(),
        // Non-UTF-8 messages come as an array of bytes.
        serde_json::Value::Array(bytes) => String::from_utf8_lossy(
            &bytes.iter().filter_map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect::<Vec<_>>(),
        )
        .into_owned(),
        _ => return None,
    };
    let level = match v["PRIORITY"].as_str().and_then(|p| p.parse::<u8>().ok()) {
        Some(0..=2) => LogLevel::Critical,
        Some(3) => LogLevel::Error,
        Some(4) => LogLevel::Warning,
        Some(5) => LogLevel::Notice,
        Some(7) => LogLevel::Debug,
        _ => LogLevel::Info,
    };
    let at = v["__REALTIME_TIMESTAMP"]
        .as_str()
        .and_then(|t| t.parse::<i64>().ok())
        .map_or_else(unix_now, |us| us / 1_000_000);
    Some(LogEntry { at, level, message: cut(&message) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_lines_parse() {
        let line = r#"{"MESSAGE":"Started nginx","PRIORITY":"6","__REALTIME_TIMESTAMP":"1700000000123456"}"#;
        assert_eq!(
            journal_entry(line),
            Some(LogEntry { at: 1_700_000_000, level: LogLevel::Info, message: "Started nginx".into() })
        );
        let bytes = r#"{"MESSAGE":[104,105],"PRIORITY":"3"}"#;
        assert_eq!(journal_entry(bytes).map(|e| (e.level, e.message)), Some((LogLevel::Error, "hi".into())));
        assert_eq!(journal_entry("not json"), None);
    }

    #[test]
    fn units_and_paths_are_checked() {
        assert!(is_unit_name("nginx.service") && is_unit_name("getty@tty1.service"));
        assert!(!is_unit_name("--since=yesterday") && !is_unit_name("a b") && !is_unit_name("x;rm"));
        let dir = std::env::temp_dir().join(format!("intf-logs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("app.log");
        std::fs::write(&file, "").expect("file");
        let allowed = vec![dir.clone()];
        assert!(allowed_path(&file, &allowed).is_ok());
        assert!(allowed_path(Path::new("relative.log"), &allowed).is_err());
        assert!(allowed_path(&dir.join("../etc/passwd"), &allowed).is_err());
        assert!(allowed_path(Path::new("/etc/passwd"), &allowed).is_err());
        #[cfg(unix)]
        {
            let link = dir.join("sneaky.log");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink("/etc/hosts", &link).expect("symlink");
            assert!(allowed_path(&link, &allowed).is_err(), "a symlink out of the directory is refused");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn levels_are_guessed_and_lines_cut() {
        assert_eq!(guess_level("2026/12/02 [error] 12#0: upstream timed out"), LogLevel::Error);
        assert_eq!(guess_level("WARNING: low disk"), LogLevel::Warning);
        assert_eq!(guess_level("GET / 200"), LogLevel::Info);
        assert_eq!(cut(&"é".repeat(3000)).len(), MAX_LOG_LINE);
    }

    #[tokio::test]
    async fn the_spool_batches_drops_when_full_and_reports_errors() {
        let s = Shipper::new(Mode::Fake, vec![]);
        assert!(s.take().is_none(), "nothing to say");
        for n in 0..SPOOL + 3 {
            s.push(1, LogEntry { at: 0, level: LogLevel::Info, message: n.to_string() });
        }
        s.set_error(2, Some("can't read".into()));
        let first = s.take().expect("a batch");
        let one = first.iter().find(|b| b.source == 1).expect("source 1");
        assert_eq!((one.lines.len(), one.dropped), (MAX_LOG_BATCH, 3));
        assert_eq!(first.iter().find(|b| b.source == 2).and_then(|b| b.error.clone()).as_deref(), Some("can't read"));
        let second = s.take().expect("more");
        assert_eq!(
            (second.len(), second[0].lines.len(), second[0].dropped),
            (1, MAX_LOG_BATCH, 0),
            "an unchanged error isn't resent alone"
        );
        s.set_error(2, Some("can't read".into()));
        assert!(s.take().is_some_and(|b| b.len() == 1 && b[0].source == 1), "nor when set again to the same");
    }

    #[tokio::test]
    async fn files_are_tailed_through_rotation() {
        let dir = std::env::temp_dir().join(format!("intf-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("app.log");
        std::fs::write(&file, "old line\n").expect("file");
        let s = Shipper::new(Mode::System, vec![dir.clone()]);
        s.apply(&[LogSource { id: 7, kind: LogKind::File, target: file.display().to_string() }]);
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::write(&file, "old line\nnew error line\n").expect("append");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let got = s.take().expect("lines");
        assert_eq!(
            got[0].lines.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["new error line"],
            "from the end only"
        );
        assert_eq!(got[0].lines[0].level, LogLevel::Error);
        // Rotated: a new file in its place is read from the start.
        std::fs::remove_file(&file).expect("rotate");
        std::fs::write(&file, "fresh\n").expect("new file");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let got = s.take().expect("lines");
        assert_eq!(got[0].lines.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(), ["fresh"]);
        s.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
