//! Terminals: a shell in a pseudo-terminal, its output streamed to the server.

use base64::{Engine, engine::general_purpose::STANDARD};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};
use uuid::Uuid;

use crate::host::Mode;

/// What the session loop sends a running terminal.
pub enum Command {
    /// Keystrokes.
    Input(Vec<u8>),
    /// New size.
    Resize {
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
}

/// A running terminal. Dropping it ends the shell.
pub struct Handle {
    /// Where its input goes.
    pub tx: mpsc::Sender<Command>,
}

/// A plain Unix user name: `[a-z_][a-z0-9_-]{0,31}`.
pub fn is_unix_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c == '_')
        && s.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Start a terminal for `user` (already checked against the allowlist). Output and the
/// end go to `out`.
pub fn open(
    mode: Mode,
    session: Uuid,
    user: &str,
    cols: u16,
    rows: u16,
    out: mpsc::Sender<proto::AgentMessage>,
) -> Handle {
    let (tx, rx) = mpsc::channel(64);
    let user = user.to_owned();
    tokio::spawn(async move {
        let reason = match mode {
            Mode::System => system(&user, cols, rows, rx, &out, session).await,
            Mode::Fake => fake(rx, &out, session).await,
        };
        let _ = out.send(proto::AgentMessage::TerminalClosed { session, reason }).await;
    });
    Handle { tx }
}

async fn output(out: &mpsc::Sender<proto::AgentMessage>, session: Uuid, bytes: &[u8]) -> bool {
    out.send(proto::AgentMessage::TerminalOutput { session, data: STANDARD.encode(bytes).into() }).await.is_ok()
}

/// `su - <user>` in a pty: a login shell, as that user (the agent runs as root).
async fn system(
    user: &str,
    cols: u16,
    rows: u16,
    mut rx: mpsc::Receiver<Command>,
    out: &mpsc::Sender<proto::AgentMessage>,
    session: Uuid,
) -> String {
    let (pty, pts) = match pty_process::open() {
        Ok(p) => p,
        Err(e) => return format!("couldn't open a terminal: {e}"),
    };
    if let Err(e) = pty.resize(pty_process::Size::new(rows, cols)) {
        tracing::warn!(error = %e, "terminal size");
    }
    let mut child = match pty_process::Command::new("su").args(["-", user]).kill_on_drop(true).spawn(pts) {
        Ok(c) => c,
        Err(e) => return format!("couldn't start a shell for {user}: {e}"),
    };
    let (mut reader, mut writer) = pty.into_split();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        tokio::select! {
            read = reader.read(&mut buf) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => if !output(out, session, &buf[..n]).await { break },
            },
            cmd = rx.recv() => match cmd {
                Some(Command::Input(bytes)) => if writer.write_all(&bytes).await.is_err() { break },
                Some(Command::Resize { cols, rows }) => { let _ = writer.resize(pty_process::Size::new(rows, cols)); }
                // The server closed it.
                None => return "closed".into(),
            },
            status = child.wait() => {
                return status.map_or_else(|e| e.to_string(), |s| format!("shell exited ({s})"));
            }
        }
    }
    "shell exited".into()
}

/// Echoes input; `exit` + Enter ends it.
async fn fake(mut rx: mpsc::Receiver<Command>, out: &mpsc::Sender<proto::AgentMessage>, session: Uuid) -> String {
    let _ = output(out, session, b"fake shell\r\n$ ").await;
    while let Some(cmd) = rx.recv().await {
        if let Command::Input(bytes) = cmd {
            if bytes == b"exit\r" {
                return "shell exited".into();
            }
            let _ = output(out, session, &bytes).await;
        }
    }
    "closed".into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn unix_names() {
        for ok in ["sam", "root", "_svc", "user-1"] {
            assert!(super::is_unix_name(ok), "{ok}");
        }
        for bad in ["", "-c", "Sam", "a b", "x;rm", &"a".repeat(33)] {
            assert!(!super::is_unix_name(bad), "{bad}");
        }
    }
}
