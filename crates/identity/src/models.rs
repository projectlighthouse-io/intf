//! Laravel models over the two-factor and passkey tables, private to `identity` (only it reads
//! them). Teams are `store`'s models (`store::TeamRow`, ...), which `store` reads too.
//!
//! Byte for byte the toolkit's rows (see the modules): sealed secrets, hashes and credential
//! ids are opaque bytes; uuids are stored as Laravel stores them (text on SQLite, `UUID` on
//! Postgres); `created_at` is Laravel's timestamp, every other time unix seconds.

use laravel::{db::Json, model::model, time::Timestamp};
use uuid::Uuid;

use crate::passkeys::Credential;

/// A user's TOTP secret; `confirmed_at` is `None` until the first valid code.
#[model(table = "totp_secrets")]
pub(crate) struct TotpSecretRow {
    #[key]
    pub user_id: i64,
    /// Sealed for `factor2/totp:{user_id}`; never the plain secret.
    pub secret_encrypted: Vec<u8>,
    /// Unix seconds.
    pub confirmed_at: Option<i64>,
    /// The last accepted time step: a code for it or an older one is a replay.
    pub last_used_step: Option<i64>,
    pub created_at: Timestamp,
}

/// One backup code, stored as the SHA-256 of its normal form.
#[model(table = "backup_codes")]
pub(crate) struct BackupCodeRow {
    pub id: i64,
    pub user_id: i64,
    pub code_hash: Vec<u8>,
    /// Unix seconds; `None` while unused.
    pub used_at: Option<i64>,
}

/// A browser that skips the challenge; its cookie's token is stored hashed.
#[model(table = "trusted_devices")]
pub(crate) struct TrustedDeviceRow {
    pub id: i64,
    pub uuid: Uuid,
    pub user_id: i64,
    /// SHA-256 of the cookie's token.
    pub token_hash: Vec<u8>,
    pub user_agent: Option<String>,
    pub ip: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
    /// Unix seconds.
    pub last_used_at: Option<i64>,
    pub created_at: Timestamp,
}

/// A passkey: webauthn-rs' `Passkey` as serde JSON (TEXT on SQLite, `jsonb` on Postgres).
#[model(table = "passkeys")]
pub(crate) struct PasskeyRow {
    pub id: i64,
    pub public_id: Uuid,
    pub user_id: i64,
    pub name: String,
    pub credential_id: Vec<u8>,
    /// One per user, reused by each of their passkeys.
    pub user_handle: Uuid,
    pub credential: Json<Credential>,
    /// Unix seconds.
    pub last_used_at: Option<i64>,
    pub created_at: Timestamp,
}
