//! Identity for intf beyond what Laravel for Rust's auth gives: teams, two-factor sign-in
//! (TOTP, backup codes, trusted browsers) and passkeys, on the tables the toolkit crates used,
//! byte for byte. [`legacy`] reads what the toolkit wrote (encrypted secrets, signed and
//! encrypted cookies), so nothing stored has to be migrated.
//!
//! The modules take what they need from the app as traits, so they run (and are tested)
//! without a Laravel context: [`Sealer`] for encryption, [`SessionData`] for the session.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

pub mod legacy;
pub mod passkeys;
pub mod teams;
pub mod two_factor;

/// Encryption of stored secrets. The app's implementation writes Laravel's format and reads
/// both Laravel's and the toolkit's ([`legacy::Keys::open`]), so rows the toolkit wrote keep
/// working. `purpose` binds a value to its use (e.g. `factor2/totp:{user_id}`): a value sealed
/// for one purpose doesn't open for another.
pub trait Sealer: Send + Sync + 'static {
    /// Seal `plain` for `purpose`.
    ///
    /// # Errors
    /// The app couldn't encrypt (no key).
    fn seal(&self, purpose: &str, plain: &[u8]) -> Result<Vec<u8>, Error>;

    /// Open a value sealed for `purpose`, in either format. `None` if it doesn't open.
    fn open(&self, purpose: &str, sealed: &[u8]) -> Option<Vec<u8>>;
}

/// The signed-in browser's session, as JSON values by key. The app's implementation is
/// Laravel's session; [`MemorySession`] is one browser in memory, for tests.
pub trait SessionData: Send + Sync {
    /// The value under `key`.
    fn get(&self, key: &str) -> Option<serde_json::Value>;
    /// Set `key`.
    fn put(&self, key: &str, value: serde_json::Value);
    /// Remove `key`, returning what was there.
    fn take(&self, key: &str) -> Option<serde_json::Value>;
}

/// A [`SessionData`] in memory: one browser.
#[derive(Default)]
pub struct MemorySession(Mutex<HashMap<String, serde_json::Value>>);

impl SessionData for MemorySession {
    fn get(&self, key: &str) -> Option<serde_json::Value> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned()
    }

    fn put(&self, key: &str, value: serde_json::Value) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_owned(), value);
    }

    fn take(&self, key: &str) -> Option<serde_json::Value> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(key)
    }
}

/// What went wrong below the HTTP layer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database.
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    /// Encryption.
    #[error("encryption failed")]
    Crypto,
}
