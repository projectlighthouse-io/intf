//! What the agent keeps between runs: one JSON file, readable only by its owner.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The agent's identity after joining.
#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    /// Control plane URL.
    pub server: String,
    /// This machine's public id.
    pub machine: Uuid,
    /// Proves who this machine is. Secret.
    pub credential: String,
    /// WireGuard private key, base64. Secret.
    pub private_key: String,
}

impl std::fmt::Debug for State {
    /// The secrets never print.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").field("server", &self.server).field("machine", &self.machine).finish_non_exhaustive()
    }
}

/// `<dir>/state.json`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

/// Read the state, if the machine has joined.
pub fn load(dir: &Path) -> std::io::Result<Option<State>> {
    match std::fs::read(path(dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Write the state, mode 0600, through a temp file so a crash can't leave half of it.
pub fn save(dir: &Path, state: &State) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("state.json.tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(state).map_err(std::io::Error::other)?)?;
    file.sync_all()?;
    std::fs::rename(tmp, path(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("intf-agent-state-{}", std::process::id()));
        assert!(load(&dir).expect("read").is_none());
        let state = State {
            server: "https://x".into(),
            machine: Uuid::now_v7(),
            credential: "c".into(),
            private_key: "k".into(),
        };
        save(&dir, &state).expect("save");
        let back = load(&dir).expect("read").expect("state");
        assert_eq!(back.machine, state.machine);
        let mode = std::fs::metadata(path(&dir)).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!format!("{back:?}").contains("credential: \"c\""));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
