//! Self-update. The panel offers a release (its version, the download path, the binary's
//! SHA-256 and an ed25519 signature over that digest). The agent downloads it, checks both
//! against the release key built into it (`release.pub`; the private key is kept offline),
//! swaps its own binary, leaves a marker next to it and exits; the service manager starts
//! the new one. The new agent must get a config from the panel within [`COMMIT_WITHIN`]:
//! then it removes the marker. If it doesn't, it puts the previous binary back and exits,
//! and the old agent comes back.
//!
//! An agent built without a release key refuses every update.

use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::host::{Host, Mode};

/// How long a new agent has to reach the panel before it rolls back.
pub const COMMIT_WITHIN: Duration = Duration::from_secs(60);

/// Largest agent binary accepted.
const MAX_SIZE: u64 = 100 << 20;

/// The release public key this agent trusts: 32 bytes, from `crates/agent/release.pub`
/// (base64; `#` lines and blank lines are ignored). `None` when the file has no key.
pub fn built_in_key() -> Option<Vec<u8>> {
    parse_key(include_str!("../release.pub"))
}

/// A base64 ed25519 public key, ignoring comments and blank lines.
pub fn parse_key(text: &str) -> Option<Vec<u8>> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    STANDARD.decode(line).ok().filter(|k| k.len() == 32)
}

/// Check `bytes` against the expected SHA-256 (hex) and the signature (base64) over it.
///
/// # Errors
/// Which check failed.
pub fn verify(bytes: &[u8], sha256_hex: &str, signature_b64: &str, key: &[u8]) -> Result<(), String> {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if !hex.eq_ignore_ascii_case(sha256_hex.trim()) {
        return Err(format!("sha256 mismatch: got {hex}"));
    }
    let signature = STANDARD.decode(signature_b64.trim()).map_err(|_| "the signature isn't base64".to_owned())?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(digest.as_ref(), &signature)
        .map_err(|_| "the signature doesn't match the release key".to_owned())
}

/// Left next to the binary while a new version proves itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// The version replaced.
    pub from: String,
    /// The version installed.
    pub to: String,
    /// Where the replaced binary is kept.
    pub previous: PathBuf,
}

fn marker_path(exe: &Path) -> PathBuf {
    exe.with_extension("update.json")
}

/// At startup: a marker for this version means it must prove itself (the caller arms the
/// watchdog); one for another version is stale (an earlier rollback) and is removed.
pub fn pending(exe: &Path, version: &str) -> Option<Marker> {
    let path = marker_path(exe);
    let marker: Marker = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    if marker.to == version {
        Some(marker)
    } else {
        let _ = std::fs::remove_file(&path);
        None
    }
}

/// The new version reached the panel: keep it.
pub fn commit(exe: &Path) {
    if std::fs::remove_file(marker_path(exe)).is_ok() {
        tracing::info!("kept the new version");
    }
}

/// Put the previous binary back and remove the marker.
///
/// # Errors
/// The rename failed.
pub fn roll_back(exe: &Path, marker: &Marker) -> std::io::Result<()> {
    std::fs::rename(&marker.previous, exe)?;
    let _ = std::fs::remove_file(marker_path(exe));
    Ok(())
}

/// Watch a new version: if the panel hasn't sent a config within [`COMMIT_WITHIN`], roll
/// back and exit so the service manager starts the previous agent.
pub fn arm_watchdog(host: &Host, exe: PathBuf, marker: Marker) {
    let committed = host.update_committed.clone();
    tokio::spawn(async move {
        tokio::time::sleep(COMMIT_WITHIN).await;
        if committed.load(Ordering::SeqCst) {
            return;
        }
        tracing::error!(from = %marker.from, to = %marker.to, "the new agent never reached the panel: rolling back");
        match roll_back(&exe, &marker) {
            Ok(()) => std::process::exit(1),
            Err(e) => tracing::error!(error = %e, "rolling back"),
        }
    });
}

/// Install `version` from `server` + `path`. Real hosts download with `curl`, verify,
/// swap the binary and exit; the fake driver only takes the new version number.
///
/// # Errors
/// Why it wasn't installed; the running agent carries on.
pub async fn install(host: &Host, server: &str, offer: &proto::UpdateOffer) -> Result<(), String> {
    let key =
        host.release_key.as_deref().ok_or("this agent was built without a release key; it can't update itself")?;
    if host.mode == Mode::Fake {
        // No binary to swap: take the new version number, as if restarted into it.
        *host.version.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = offer.version.clone();
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| format!("where am I: {e}"))?;
    let new = exe.with_extension("new");
    let url = format!("{}{}", server.trim_end_matches('/'), offer.path);
    let status = tokio::process::Command::new("curl")
        .args(["-fsSL", "--max-filesize", &MAX_SIZE.to_string(), "-o"])
        .arg(&new)
        .arg(&url)
        .status()
        .await
        .map_err(|e| format!("running curl: {e}"))?;
    if !status.success() {
        return Err(format!("downloading {url} failed ({status})"));
    }
    let bytes = tokio::fs::read(&new).await.map_err(|e| e.to_string())?;
    if let Err(e) = verify(&bytes, &offer.sha256, &offer.signature, key) {
        let _ = tokio::fs::remove_file(&new).await;
        return Err(e);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).await.map_err(|e| e.to_string())?;
    }
    let previous = exe.with_extension("previous");
    let marker =
        Marker { from: env!("CARGO_PKG_VERSION").to_owned(), to: offer.version.clone(), previous: previous.clone() };
    let json = serde_json::to_vec(&marker).map_err(|e| e.to_string())?;
    tokio::fs::write(marker_path(&exe), json).await.map_err(|e| e.to_string())?;
    tokio::fs::rename(&exe, &previous).await.map_err(|e| e.to_string())?;
    if let Err(e) = tokio::fs::rename(&new, &exe).await {
        let _ = tokio::fs::rename(&previous, &exe).await;
        let _ = tokio::fs::remove_file(marker_path(&exe)).await;
        return Err(e.to_string());
    }
    tracing::warn!(to = %offer.version, "installed; restarting into it");
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use ring::{rand::SystemRandom, signature::KeyPair};

    use super::*;

    fn keypair() -> ring::signature::Ed25519KeyPair {
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("key");
        ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("key")
    }

    /// What `scripts/sign-agents.sh` makes: hex SHA-256, and the signature over the digest.
    fn sign(kp: &ring::signature::Ed25519KeyPair, bytes: &[u8]) -> (String, String) {
        let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
        let hex = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        (hex, STANDARD.encode(kp.sign(digest.as_ref())))
    }

    #[test]
    fn releases_verify_only_with_the_right_bytes_digest_and_key() {
        let kp = keypair();
        let key = kp.public_key().as_ref().to_vec();
        let (sha, sig) = sign(&kp, b"agent v2");
        assert!(verify(b"agent v2", &sha, &sig, &key).is_ok());
        assert!(verify(b"agent v3", &sha, &sig, &key).expect_err("other bytes").contains("sha256"));
        let (sha3, _) = sign(&kp, b"agent v3");
        assert!(verify(b"agent v3", &sha3, &sig, &key).expect_err("other digest").contains("signature"));
        let other = keypair();
        assert!(verify(b"agent v2", &sha, &sig, other.public_key().as_ref()).is_err(), "another key");
    }

    #[test]
    fn keys_parse_from_the_file_format() {
        let key = STANDARD.encode([7u8; 32]);
        assert_eq!(parse_key(&format!("# intf release key\n\n{key}\n")), Some(vec![7; 32]));
        assert_eq!(parse_key("# no key yet\n"), None);
        assert_eq!(parse_key("dG9vIHNob3J0"), None, "not 32 bytes");
    }

    #[test]
    fn markers_commit_go_stale_and_roll_back() {
        let dir = std::env::temp_dir().join(format!("intf-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let exe = dir.join("intf-agent");
        let previous = dir.join("intf-agent.previous");
        std::fs::write(&exe, "new").expect("exe");
        std::fs::write(&previous, "old").expect("previous");
        let marker = Marker { from: "0.1.0".into(), to: "0.2.0".into(), previous: previous.clone() };
        std::fs::write(marker_path(&exe), serde_json::to_vec(&marker).expect("json")).expect("marker");

        assert_eq!(pending(&exe, "0.2.0"), Some(marker.clone()), "the new version must prove itself");
        roll_back(&exe, &marker).expect("roll back");
        assert_eq!(std::fs::read_to_string(&exe).expect("exe"), "old");
        assert_eq!(pending(&exe, "0.1.0"), None, "nothing left");

        std::fs::write(marker_path(&exe), serde_json::to_vec(&marker).expect("json")).expect("marker");
        assert_eq!(pending(&exe, "0.1.0"), None, "a marker for another version is stale");
        assert!(!marker_path(&exe).exists(), "and removed");
        std::fs::write(marker_path(&exe), serde_json::to_vec(&marker).expect("json")).expect("marker");
        commit(&exe);
        assert!(!marker_path(&exe).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
