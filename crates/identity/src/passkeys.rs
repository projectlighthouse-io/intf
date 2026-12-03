//! Passkeys (WebAuthn, on `webauthn-rs`): passwordless sign-in with discoverable
//! credentials, a passkey as the second factor of a password login, and sudo mode with a
//! passkey. A drop-in for the toolkit's `passkeys` crate on the same `passkeys` table: the
//! stored credential is webauthn-rs 0.6.2's `Passkey` as serde JSON, so every passkey the
//! toolkit enrolled still signs in, and ceremonies use the same session keys.
//!
//! Every ceremony is two requests. `start_*` returns options for the browser
//! (`navigator.credentials.create/get`) and keeps the ceremony state in the session for
//! five minutes; `finish_*` checks the browser's answer against it. A state is read once,
//! whatever the outcome.
//!
//! [`Passkeys`] doesn't log anyone in, check sudo mode or rate limit: the app does. The
//! session must be stored server side: a client-side session would let a browser replay
//! an old challenge.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use domain::{
    ids::StoredUuid,
    time::{Stamp, Timestamp},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::types::Json;
use store::{Pool, run};
use uuid::Uuid;
use webauthn_rs::prelude::{
    AuthenticationResult, DiscoverableAuthentication, PasskeyAuthentication, PasskeyRegistration, Webauthn,
    WebauthnBuilder,
};
use webauthn_rs_proto::ResidentKeyRequirement;

/// What the browser sends and receives, and the stored credential (webauthn-rs' `Passkey`).
pub use webauthn_rs::prelude::{
    CreationChallengeResponse, Passkey as Credential, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse, Url, WebauthnError,
};

use crate::SessionData;

/// Session key of a registration: `(user_id, user_handle, PasskeyRegistration)`.
pub const REGISTER: &str = "_passkeys_register";
/// Session key of a second factor or sudo confirmation: `(user_id, PasskeyAuthentication)`.
pub const SECOND_FACTOR: &str = "_passkeys_second_factor";
/// Session key of a passwordless sign-in: `DiscoverableAuthentication`.
pub const LOGIN: &str = "_passkeys_login";
/// How long a ceremony waits for the browser: webauthn-rs' default authenticator timeout.
const CEREMONY_SECS: i64 = 300;

/// Why a passkey operation failed.
#[derive(Debug, thiserror::Error)]
pub enum PasskeyError {
    /// No ceremony was started in this session, it expired, it was already used, or it
    /// was started for another user: start again.
    #[error("no passkey ceremony is waiting in this session")]
    NoCeremony,
    /// A second factor or confirmation for a user without passkeys.
    #[error("the user has no passkeys")]
    NoPasskeys,
    /// The browser's answer didn't verify (wrong challenge, origin, signature, ...).
    #[error("the passkey was rejected: {0}")]
    Rejected(WebauthnError),
    /// This credential is already registered (to this or another account).
    #[error("this passkey is already registered")]
    AlreadyRegistered,
    /// The answer names a credential that isn't stored, or isn't this user's.
    #[error("unknown passkey")]
    UnknownCredential,
    /// The app URL or name can't make a relying party.
    #[error("passkeys configuration: {0}")]
    Config(String),
    /// webauthn-rs couldn't start a ceremony (a server-side failure, not the browser's).
    #[error("couldn't start a passkey ceremony: {0}")]
    Start(WebauthnError),
    /// The ceremony state couldn't be written to the session.
    #[error("passkey ceremony state: {0}")]
    State(#[from] serde_json::Error),
    /// The database.
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
}

/// A user's passkey, as the account page lists it: no internal ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Passkey {
    /// Names the passkey in URLs and JSON (UUIDv7).
    pub public_id: Uuid,
    /// What the user called it, trimmed.
    pub name: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Unix seconds; `None` until first used.
    pub last_used_at: Option<i64>,
}

/// A passkey that just verified, and whose it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Used {
    /// The owner: for a passwordless sign-in, the user to log in.
    pub user_id: i64,
    /// The passkey, with `last_used_at` set to now.
    pub passkey: Passkey,
}

/// A row of `passkeys`.
/// Uuids and `created_at` as stored (text or `UUID`; a Laravel timestamp).
type Row = (i64, StoredUuid, i64, String, Vec<u8>, StoredUuid, Json<Credential>, Option<i64>, Stamp);

struct Stored {
    id: i64,
    user_id: i64,
    user_handle: Uuid,
    credential: Credential,
    passkey: Passkey,
}

impl From<Row> for Stored {
    fn from(row: Row) -> Self {
        let (id, public_id, user_id, name, _credential_id, user_handle, Json(credential), last_used_at, created_at) =
            row;
        let (public_id, user_handle, created_at) = (public_id.0, user_handle.0, created_at.0.secs());
        Self { id, user_id, user_handle, credential, passkey: Passkey { public_id, name, created_at, last_used_at } }
    }
}

const SELECT: &str = "SELECT id, public_id, user_id, name, credential_id, user_handle, credential, last_used_at, \
                      created_at FROM passkeys";

/// A ceremony waiting in the session (the toolkit's shape).
#[derive(Serialize, Deserialize)]
struct Ceremony<T> {
    state: T,
    expires_at: i64,
}

/// Passkeys over the `passkeys` table. Cheap to clone.
#[derive(Clone)]
pub struct Passkeys {
    pool: Pool,
    webauthn: Arc<Webauthn>,
}

impl Passkeys {
    /// `app_url` is the origin browsers see (`https://acme.test`, or `http://localhost:3000`
    /// in development); its host is the relying party id passkeys are bound to, so changing
    /// it orphans every passkey. `app_name` is shown in the browser's passkey dialog.
    ///
    /// # Errors
    /// [`PasskeyError::Config`] if the URL doesn't parse or has no host.
    pub fn new(pool: impl Into<Pool>, app_url: &str, app_name: &str) -> Result<Self, PasskeyError> {
        let config = |e: &dyn std::fmt::Display| PasskeyError::Config(e.to_string());
        let origin = Url::parse(app_url).map_err(|e| config(&e))?;
        let rp_id = origin.host_str().ok_or_else(|| config(&"the app URL has no host"))?.to_owned();
        let webauthn =
            WebauthnBuilder::new(&rp_id, &origin).and_then(|b| b.rp_name(app_name).build()).map_err(|e| config(&e))?;
        Ok(Self { pool: pool.into(), webauthn: Arc::new(webauthn) })
    }

    /// The user's passkeys, newest first.
    ///
    /// # Errors
    /// The database.
    pub async fn list(&self, user: i64) -> Result<Vec<Passkey>, PasskeyError> {
        Ok(self.stored(user).await?.into_iter().map(|s| s.passkey).collect())
    }

    /// Start adding a passkey for a signed-in user. `user_name` (the email) and
    /// `display_name` label it in the browser and password manager. Asks for a discoverable
    /// credential, so the passkey can sign in without a username; the user's existing
    /// passkeys are excluded.
    ///
    /// # Errors
    /// The database, or the session state.
    pub async fn start_registration(
        &self,
        session: &dyn SessionData,
        user: i64,
        user_name: &str,
        display_name: &str,
    ) -> Result<CreationChallengeResponse, PasskeyError> {
        let existing = self.stored(user).await?;
        // One handle per user, random: it's what a discoverable credential gives back at sign-in.
        let handle = existing.first().map_or_else(Uuid::new_v4, |p| p.user_handle);
        let exclude = existing.iter().map(|p| p.credential.cred_id().clone()).collect();
        let (mut options, state) = self
            .webauthn
            .start_passkey_registration(handle, user_name, display_name, Some(exclude))
            .map_err(PasskeyError::Start)?;
        // webauthn-rs discourages resident keys; passwordless sign-in needs them. `Preferred`
        // lets security keys without storage still register (then only as a second factor).
        if let Some(selection) = options.public_key.authenticator_selection.as_mut() {
            selection.resident_key = Some(ResidentKeyRequirement::Preferred);
        }
        put(session, REGISTER, &(user, handle, state))?;
        Ok(options)
    }

    /// Check the browser's answer and store the passkey as `name` (trimmed).
    ///
    /// # Errors
    /// [`PasskeyError::NoCeremony`] (none, expired, or started for another user),
    /// [`PasskeyError::Rejected`], [`PasskeyError::AlreadyRegistered`], or the database.
    pub async fn finish_registration(
        &self,
        session: &dyn SessionData,
        user: i64,
        name: &str,
        answer: &RegisterPublicKeyCredential,
    ) -> Result<Passkey, PasskeyError> {
        let (owner, handle, state): (i64, Uuid, PasskeyRegistration) = take(session, REGISTER)?;
        if owner != user {
            return Err(PasskeyError::NoCeremony);
        }
        let credential = self.webauthn.finish_passkey_registration(answer, &state).map_err(PasskeyError::Rejected)?;
        let credential_id: &[u8] = credential.cred_id().as_ref();
        if self.by_credential_id(credential_id).await?.is_some() {
            return Err(PasskeyError::AlreadyRegistered);
        }
        let passkey =
            Passkey { public_id: Uuid::now_v7(), name: name.trim().to_owned(), created_at: now(), last_used_at: None };
        let added = run!(&self.pool, |p| {
            sqlx::query(
                "INSERT INTO passkeys (public_id, user_id, name, credential_id, user_handle, credential, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(StoredUuid(passkey.public_id))
            .bind(user)
            .bind(&passkey.name)
            .bind(credential_id)
            .bind(StoredUuid(handle))
            .bind(Json(&credential))
            .bind(Stamp(Timestamp(passkey.created_at)))
            .execute(p)
            .await
            .map(drop)
        });
        match added {
            Ok(_) => Ok(passkey),
            // Registered by a concurrent request since the check above.
            Err(e) if e.as_database_error().is_some_and(sqlx::error::DatabaseError::is_unique_violation) => {
                Err(PasskeyError::AlreadyRegistered)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Second factor (after a correct password) or sudo confirmation: ask for one of the
    /// user's passkeys.
    ///
    /// # Errors
    /// [`PasskeyError::NoPasskeys`], the database, or the session state.
    pub async fn start_authentication(
        &self,
        session: &dyn SessionData,
        user: i64,
    ) -> Result<RequestChallengeResponse, PasskeyError> {
        let credentials: Vec<Credential> = self.stored(user).await?.into_iter().map(|s| s.credential).collect();
        if credentials.is_empty() {
            return Err(PasskeyError::NoPasskeys);
        }
        let (options, state) = self.webauthn.start_passkey_authentication(&credentials).map_err(PasskeyError::Start)?;
        put(session, SECOND_FACTOR, &(user, state))?;
        Ok(options)
    }

    /// Check a second factor or confirmation for `user`.
    ///
    /// # Errors
    /// [`PasskeyError::NoCeremony`] (none, expired, or started for another user),
    /// [`PasskeyError::Rejected`], [`PasskeyError::UnknownCredential`] (not stored, or not
    /// this user's), or the database.
    pub async fn finish_authentication(
        &self,
        session: &dyn SessionData,
        user: i64,
        answer: &PublicKeyCredential,
    ) -> Result<Used, PasskeyError> {
        let (owner, state): (i64, PasskeyAuthentication) = take(session, SECOND_FACTOR)?;
        if owner != user {
            return Err(PasskeyError::NoCeremony);
        }
        let result = self.webauthn.finish_passkey_authentication(answer, &state).map_err(PasskeyError::Rejected)?;
        let stored = self
            .by_credential_id(result.cred_id())
            .await?
            .filter(|s| s.user_id == user)
            .ok_or(PasskeyError::UnknownCredential)?;
        self.used(stored, &result).await
    }

    /// Passwordless: options without a username (empty `allowCredentials`); the browser
    /// lists the passkeys it holds for this site. The options ask for conditional mediation
    /// (autofill); pass only `publicKey` to the browser for a modal prompt.
    ///
    /// # Errors
    /// The session state.
    pub fn start_login(&self, session: &dyn SessionData) -> Result<RequestChallengeResponse, PasskeyError> {
        let (options, state) = self.webauthn.start_discoverable_authentication().map_err(PasskeyError::Start)?;
        put(session, LOGIN, &state)?;
        Ok(options)
    }

    /// Check a passwordless sign-in. On success, log in [`Used::user_id`]: the passkey
    /// verified the user (PIN or biometrics), so no second factor is asked.
    ///
    /// # Errors
    /// [`PasskeyError::NoCeremony`], [`PasskeyError::Rejected`],
    /// [`PasskeyError::UnknownCredential`] (not stored, or the user handle doesn't match),
    /// or the database.
    pub async fn finish_login(
        &self,
        session: &dyn SessionData,
        answer: &PublicKeyCredential,
    ) -> Result<Used, PasskeyError> {
        let state: DiscoverableAuthentication = take(session, LOGIN)?;
        let (handle, credential_id) =
            self.webauthn.identify_discoverable_authentication(answer).map_err(PasskeyError::Rejected)?;
        let stored = self
            .by_credential_id(credential_id)
            .await?
            .filter(|s| s.user_handle == handle)
            .ok_or(PasskeyError::UnknownCredential)?;
        let result = self
            .webauthn
            .finish_discoverable_authentication_v2(answer, state, &stored.credential)
            .map_err(PasskeyError::Rejected)?;
        self.used(stored, &result).await
    }

    /// Rename (trimmed). `false` if the user has no passkey with this id.
    ///
    /// # Errors
    /// The database.
    pub async fn rename(&self, user: i64, passkey: Uuid, name: &str) -> Result<bool, PasskeyError> {
        let done = run!(&self.pool, |p| {
            sqlx::query("UPDATE passkeys SET name = $1 WHERE user_id = $2 AND public_id = $3")
                .bind(name.trim())
                .bind(user)
                .bind(StoredUuid(passkey))
                .execute(p)
                .await
                .map(|r| r.rows_affected())
        })?;
        Ok(done > 0)
    }

    /// Remove (gate it behind sudo mode). `false` if the user has no passkey with this id.
    ///
    /// # Errors
    /// The database.
    pub async fn remove(&self, user: i64, passkey: Uuid) -> Result<bool, PasskeyError> {
        let done = run!(&self.pool, |p| {
            sqlx::query("DELETE FROM passkeys WHERE user_id = $1 AND public_id = $2")
                .bind(user)
                .bind(StoredUuid(passkey))
                .execute(p)
                .await
                .map(|r| r.rows_affected())
        })?;
        Ok(done > 0)
    }

    /// Remove all of the user's passkeys, before deleting the user (no cascades).
    ///
    /// # Errors
    /// The database.
    pub async fn delete_all(&self, user: i64) -> Result<(), PasskeyError> {
        run!(&self.pool, |p| sqlx::query("DELETE FROM passkeys WHERE user_id = $1")
            .bind(user)
            .execute(p)
            .await
            .map(drop))?;
        Ok(())
    }

    /// Record a verified use: the credential's new counter and backup flags, `last_used_at`.
    async fn used(&self, mut stored: Stored, result: &AuthenticationResult) -> Result<Used, PasskeyError> {
        stored.credential.update_credential(result);
        let at = now();
        run!(&self.pool, |p| {
            sqlx::query("UPDATE passkeys SET credential = $1, last_used_at = $2 WHERE id = $3")
                .bind(Json(&stored.credential))
                .bind(at)
                .bind(stored.id)
                .execute(p)
                .await
                .map(drop)
        })?;
        stored.passkey.last_used_at = Some(at);
        Ok(Used { user_id: stored.user_id, passkey: stored.passkey })
    }

    async fn stored(&self, user: i64) -> Result<Vec<Stored>, PasskeyError> {
        let sql = format!("{SELECT} WHERE user_id = $1 ORDER BY id DESC");
        let rows: Vec<Row> =
            run!(&self.pool, |p| sqlx::query_as(sqlx::AssertSqlSafe(&*sql)).bind(user).fetch_all(p).await)?;
        Ok(rows.into_iter().map(Stored::from).collect())
    }

    async fn by_credential_id(&self, credential_id: &[u8]) -> Result<Option<Stored>, PasskeyError> {
        let sql = format!("{SELECT} WHERE credential_id = $1");
        let row: Option<Row> = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*sql)).bind(credential_id).fetch_optional(p).await
        })?;
        Ok(row.map(Stored::from))
    }
}

fn put<T: Serialize>(session: &dyn SessionData, key: &str, state: &T) -> Result<(), PasskeyError> {
    session.put(key, serde_json::to_value(Ceremony { state, expires_at: now() + CEREMONY_SECS })?);
    Ok(())
}

/// The waiting ceremony, removed from the session: each state is read once.
fn take<T: DeserializeOwned>(session: &dyn SessionData, key: &str) -> Result<T, PasskeyError> {
    session
        .take(key)
        .and_then(|v| serde_json::from_value::<Ceremony<T>>(v).ok())
        .filter(|c| c.expires_at > now())
        .map(|c| c.state)
        .ok_or(PasskeyError::NoCeremony)
}

fn now() -> i64 {
    // A clock set before 1970 reads as 0 rather than panicking.
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
