//! Two-factor sign-in: TOTP (SHA-1, 6 digits, 30 s), single-use backup codes and trusted
//! browsers, on the toolkit `factor2` tables (`totp_secrets`, `backup_codes`,
//! `trusted_devices`), so rows it wrote keep working.
//!
//! [`TwoFactor`] doesn't log anyone in and doesn't throttle: the app checks the password,
//! then either logs in or calls [`TwoFactor::begin`]; the challenge calls
//! [`TwoFactor::challenge`] (or [`TwoFactor::pass`] after a passkey) and logs the user in.
//!
//! - Codes are accepted for the current time step and one either side, each step once.
//! - Secrets are sealed with the app's [`Sealer`] for `factor2/totp:{user_id}`.
//! - Backup codes are stored as SHA-256 hashes and work once.
//! - A trusted browser's cookie holds `{user_id}:{token}` (the app's cookie layer encrypts
//!   it); the token is stored hashed. Cookies the toolkit signed still pass.
//!
//! The single-use rules are each one conditional `UPDATE` (a model mass update whose filter
//! is the rule, reporting how many rows it changed): a TOTP step is recorded only if it is
//! newer than the last one, a backup code is spent only while unused, a trusted browser
//! counts only while unexpired. Two requests racing for the same code both run the update;
//! the database applies them one at a time and re-checks the filter, so only one changes the
//! row. Calls need a Laravel context (see the crate docs).

use std::{
    net::IpAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::time::Timestamp;
use laravel::{
    db::{self, Driver},
    model::Model,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use totp_rs::{Algorithm, Secret, TOTP};
use uuid::Uuid;

use crate::{
    Sealer, SessionData, legacy,
    models::{BackupCodeRow, TotpSecretRow, TrustedDeviceRow},
};

/// The trusted-browser cookie's name.
pub const TRUST_COOKIE: &str = "two_factor_trusted";
/// The session key of a login waiting for its second factor.
pub const PENDING_KEY: &str = "_factor2_pending";

const DIGITS: usize = 6;
const STEP: u64 = 30;
/// Steps accepted either side of now.
const SKEW: u8 = 1;
const SECRET_BYTES: usize = 20;
/// Enough of a user agent to recognise the browser.
const USER_AGENT_CHARS: usize = 512;

/// Settings, with defaults: trust 30 days, pending 5 minutes, 10 backup codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// How long "trust this browser" lasts.
    pub trust_for: Duration,
    /// How long a checked password waits for its second factor.
    pub pending_for: Duration,
    /// How many backup codes a user gets.
    pub backup_codes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self { trust_for: Duration::from_secs(30 * 86_400), pending_for: Duration::from_secs(5 * 60), backup_codes: 10 }
    }
}

/// Why a two-factor call didn't go through.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The user has no confirmed secret.
    #[error("two-factor authentication is not enabled")]
    NotEnabled,
    /// Two-factor is already on; disable it first to start over.
    #[error("two-factor authentication is already enabled")]
    AlreadyEnabled,
    /// The code is wrong, outside the window, or was used before. A pending login stays.
    #[error("the code is invalid")]
    InvalidCode,
    /// No password was checked, or it was too long ago: log in again.
    #[error("no login is waiting for a second factor")]
    NoPending,
    /// The QR code couldn't be drawn (the URI is too long for one).
    #[error("QR code: {0}")]
    Qr(String),
    /// The database, or a stored secret that doesn't open.
    #[error(transparent)]
    Other(#[from] crate::Error),
}

impl From<laravel::Error> for Error {
    fn from(e: laravel::Error) -> Self {
        Self::Other(e.into())
    }
}

/// What the user scans or types to add the account to an authenticator app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Setup {
    /// Base32, for typing in by hand.
    pub secret: String,
    /// `otpauth://totp/...`
    pub uri: String,
    /// The URI as a QR code, an `<svg>` element.
    pub qr_svg: String,
}

/// Where a user stands, for the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    /// A confirmed secret: logins ask for a code.
    pub enabled: bool,
    /// A secret waits for its first code.
    pub confirming: bool,
    /// Unused backup codes (0 while off).
    pub backup_codes_left: usize,
}

/// A code typed at the challenge.
#[derive(Clone, Copy, Debug)]
pub enum Code<'a> {
    /// Six digits from the authenticator app.
    Totp(&'a str),
    /// One of the backup codes.
    Backup(&'a str),
}

/// A finished challenge: log `user_id` in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passed {
    /// Who.
    pub user_id: i64,
    /// The user ticked "remember me" at login.
    pub remember: bool,
    /// `Some(left)` when a backup code was used.
    pub backup_codes_left: Option<usize>,
}

/// A checked password waiting for its second factor, in the session under [`PENDING_KEY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// Whose password was checked.
    pub user_id: i64,
    /// "Remember me" at login.
    pub remember: bool,
    /// Unix seconds; at or after this the login must start over.
    pub expires_at: i64,
}

/// A browser that skips the challenge. Carries no internal ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TrustedDevice {
    /// Names the device in URLs (for revoking).
    pub uuid: Uuid,
    /// The browser's user agent when it was trusted.
    pub user_agent: Option<String>,
    /// The IP it was trusted from.
    pub ip: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
    /// Unix seconds; the last login it skipped the challenge for.
    pub last_used_at: Option<i64>,
    /// Unix seconds.
    pub created_at: i64,
}

/// A user's secret row: sealed secret, confirmed at, last used step.
type SecretRow = (Vec<u8>, Option<i64>, Option<i64>);

/// Refused inside a transaction, so it rolls back; told apart from database errors after.
#[derive(Debug, thiserror::Error)]
#[error("two-factor authentication is not enabled")]
struct NotEnabled;

/// The rules over the two-factor tables. Cheap to clone.
#[derive(Clone)]
pub struct TwoFactor {
    sealer: Arc<dyn Sealer>,
    issuer: Arc<str>,
    cfg: Config,
    legacy: Option<Arc<legacy::Keys>>,
}

impl TwoFactor {
    /// `sealer` seals secrets; `issuer` is the name authenticator apps show (the app's name).
    pub fn new(sealer: Arc<dyn Sealer>, issuer: &str) -> Self {
        Self { sealer, issuer: issuer.into(), cfg: Config::default(), legacy: None }
    }

    /// Replace the defaults.
    #[must_use]
    pub fn config(mut self, cfg: Config) -> Self {
        self.cfg = cfg;
        self
    }

    /// Accept trusted-browser cookies the toolkit signed with these keys (`APP_KEY`).
    #[must_use]
    pub fn legacy_cookies(mut self, keys: legacy::Keys) -> Self {
        self.legacy = Some(Arc::new(keys));
        self
    }

    /// The settings in use (e.g. `trust_for` for the cookie's lifetime).
    pub fn settings(&self) -> &Config {
        &self.cfg
    }

    /// Where `user` stands.
    ///
    /// # Errors
    /// The database.
    pub async fn status(&self, user: i64) -> Result<Status, Error> {
        let secret = self.secret(user).await?;
        let enabled = secret.as_ref().is_some_and(|s| s.1.is_some());
        let backup_codes_left = if enabled { self.backup_codes_left(user).await? } else { 0 };
        Ok(Status { enabled, confirming: secret.is_some() && !enabled, backup_codes_left })
    }

    /// Whether logins for `user` need a second factor.
    ///
    /// # Errors
    /// The database.
    pub async fn enabled(&self, user: i64) -> Result<bool, Error> {
        Ok(self.secret(user).await?.is_some_and(|s| s.1.is_some()))
    }

    /// Start enrolment, or show the unconfirmed secret again (the same QR on a reload).
    /// `account` labels it in the app, usually the email.
    ///
    /// # Errors
    /// [`Error::AlreadyEnabled`] once confirmed; the database or the sealer.
    pub async fn setup(&self, user: i64, account: &str) -> Result<Setup, Error> {
        let secret = match self.secret(user).await? {
            Some((_, Some(_), _)) => return Err(Error::AlreadyEnabled),
            Some((sealed, None, _)) => self.open(user, &sealed)?,
            None => {
                let secret = random::<SECRET_BYTES>().to_vec();
                let sealed = self.sealer.seal(&purpose(user), &secret)?;
                // Replaces an unconfirmed secret left by a concurrent setup, never a confirmed
                // one: then the insert fails on the key instead of turning two-factor off.
                db::transaction(async move |_| {
                    TotpSecretRow::query()
                        .filter(TotpSecretRow::user_id.eq(user) & TotpSecretRow::confirmed_at.is_null())
                        .delete()
                        .await?;
                    TotpSecretRow::create().user_id(user).secret_encrypted(sealed).await?;
                    Ok(())
                })
                .await?;
                secret
            }
        };
        let encoded = Secret::Raw(secret).to_encoded().to_string();
        let issuer = utf8_percent_encode(&self.issuer, NON_ALPHANUMERIC);
        let account = utf8_percent_encode(account, NON_ALPHANUMERIC);
        let uri = format!(
            "otpauth://totp/{issuer}:{account}?secret={encoded}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={STEP}"
        );
        let qr_svg = qrcode::QrCode::new(uri.as_bytes())
            .map_err(|e| Error::Qr(e.to_string()))?
            .render::<qrcode::render::svg::Color<'_>>()
            .min_dimensions(200, 200)
            .build();
        Ok(Setup { secret: encoded, uri, qr_svg })
    }

    /// Turn two-factor on with a first valid code. Returns the backup codes: show them once,
    /// they are stored hashed.
    ///
    /// # Errors
    /// [`Error::NotEnabled`] without a setup, [`Error::AlreadyEnabled`],
    /// [`Error::InvalidCode`]; the database or the sealer.
    pub async fn confirm(&self, user: i64, code: &str) -> Result<Vec<String>, Error> {
        let (sealed, confirmed_at, _) = self.secret(user).await?.ok_or(Error::NotEnabled)?;
        if confirmed_at.is_some() {
            return Err(Error::AlreadyEnabled);
        }
        let step = self.matching_step(user, &sealed, code)?.ok_or(Error::InvalidCode)?;
        let (codes, hashes) = self.backup_code_set();
        // Confirmed once (the update is conditional), and with its backup codes: both or
        // neither.
        let confirmed = db::transaction(async move |_| {
            let done = TotpSecretRow::query()
                .filter(TotpSecretRow::user_id.eq(user) & TotpSecretRow::confirmed_at.is_null())
                .update()
                .confirmed_at(Some(now()))
                .last_used_step(Some(step))
                .await?;
            if done == 0 {
                return Ok(false);
            }
            replace_backup_codes(user, hashes).await?;
            Ok(true)
        })
        .await?;
        if confirmed { Ok(codes) } else { Err(Error::AlreadyEnabled) }
    }

    /// Turn two-factor off: deletes the secret, backup codes and trusted browsers.
    ///
    /// # Errors
    /// The database.
    pub async fn disable(&self, user: i64) -> Result<(), Error> {
        db::transaction_with_attempts(3, async move |tx| {
            // The same lock as `regenerate_backup_codes`: codes aren't written for a user
            // whose two-factor is being turned off.
            store::write_lock(tx.driver() == Driver::Postgres).await?;
            TrustedDeviceRow::query().filter(TrustedDeviceRow::user_id.eq(user)).delete().await?;
            BackupCodeRow::query().filter(BackupCodeRow::user_id.eq(user)).delete().await?;
            TotpSecretRow::query().filter(TotpSecretRow::user_id.eq(user)).delete().await?;
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// New backup codes; the old ones stop working.
    ///
    /// # Errors
    /// [`Error::NotEnabled`]; the database.
    pub async fn regenerate_backup_codes(&self, user: i64) -> Result<Vec<String>, Error> {
        let (codes, hashes) = self.backup_code_set();
        // Check and replace in one transaction, behind the write lock `disable` takes too, so
        // codes are never written for a user whose two-factor was just turned off. On SQLite
        // (one writer, deferred transactions) a write that got in after the check fails the
        // replace (`SQLITE_BUSY`), and the whole thing runs again.
        let replaced = db::transaction_with_attempts(3, async move |tx| {
            store::write_lock(tx.driver() == Driver::Postgres).await?;
            let enabled = TotpSecretRow::query()
                .filter(TotpSecretRow::user_id.eq(user) & TotpSecretRow::confirmed_at.is_not_null())
                .exists()
                .await?;
            if !enabled {
                return Err(laravel::Error::from(NotEnabled));
            }
            replace_backup_codes(user, hashes).await
        })
        .await;
        match replaced {
            Ok(()) => Ok(codes),
            Err(e) if e.is::<NotEnabled>() => Err(Error::NotEnabled),
            Err(e) => Err(e.into()),
        }
    }

    /// How many of `user`'s backup codes are unused.
    ///
    /// # Errors
    /// The database.
    pub async fn backup_codes_left(&self, user: i64) -> Result<usize, Error> {
        let n = BackupCodeRow::query()
            .filter(BackupCodeRow::user_id.eq(user) & BackupCodeRow::used_at.is_null())
            .count()
            .await?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// After a correct password for a user with two-factor on: remember the login in the
    /// session for `Config::pending_for`, instead of logging in.
    pub fn begin(&self, session: &(impl SessionData + ?Sized), user: i64, remember: bool) {
        let pending = Pending { user_id: user, remember, expires_at: now().saturating_add(secs(self.cfg.pending_for)) };
        session.put(PENDING_KEY, serde_json::json!(pending));
    }

    /// The login waiting for its second factor, if it hasn't expired (an expired one is
    /// removed).
    pub fn pending(&self, session: &(impl SessionData + ?Sized)) -> Option<Pending> {
        let pending = serde_json::from_value::<Pending>(session.get(PENDING_KEY)?).ok();
        match pending {
            Some(p) if p.expires_at > now() => Some(p),
            _ => {
                session.take(PENDING_KEY);
                None
            }
        }
    }

    /// Check the code for the pending login. On success the pending login is gone: log
    /// `user_id` in (rotating the session id). A wrong code leaves it, so the user can retry.
    ///
    /// # Errors
    /// [`Error::NoPending`], [`Error::InvalidCode`]; the database or the sealer.
    pub async fn challenge(&self, session: &(impl SessionData + ?Sized), code: Code<'_>) -> Result<Passed, Error> {
        let pending = self.pending(session).ok_or(Error::NoPending)?;
        let user = pending.user_id;
        let backup_codes_left = match code {
            Code::Totp(c) => {
                if !self.check_totp(user, c).await? {
                    return Err(Error::InvalidCode);
                }
                None
            }
            Code::Backup(c) => {
                if !self.use_backup_code(user, c).await? {
                    return Err(Error::InvalidCode);
                }
                Some(self.backup_codes_left(user).await?)
            }
        };
        session.take(PENDING_KEY);
        Ok(Passed { user_id: user, remember: pending.remember, backup_codes_left })
    }

    /// Finish the pending login with a second factor checked elsewhere (a passkey, verified
    /// for [`TwoFactor::pending`]'s user). Takes it out of the session: it passes once.
    ///
    /// # Errors
    /// [`Error::NoPending`].
    pub fn pass(&self, session: &(impl SessionData + ?Sized)) -> Result<Passed, Error> {
        let pending = session
            .take(PENDING_KEY)
            .and_then(|v| serde_json::from_value::<Pending>(v).ok())
            .filter(|p| p.expires_at > now())
            .ok_or(Error::NoPending)?;
        Ok(Passed { user_id: pending.user_id, remember: pending.remember, backup_codes_left: None })
    }

    /// Trust this browser for `Config::trust_for`. Returns the [`TRUST_COOKIE`] value to set
    /// (for that long); the app's cookie layer encrypts it.
    ///
    /// # Errors
    /// The database.
    pub async fn trust(&self, user: i64, user_agent: Option<&str>, ip: Option<IpAddr>) -> Result<String, Error> {
        let token = URL_SAFE_NO_PAD.encode(random::<32>());
        let created_at = now();
        let user_agent = user_agent.map(|ua| ua.chars().take(USER_AGENT_CHARS).collect::<String>());
        let ip = ip.map(|ip| ip.to_string());
        TrustedDeviceRow::create()
            .uuid(Uuid::now_v7())
            .user_id(user)
            .token_hash(hash_token(&token))
            .user_agent(user_agent)
            .ip(ip)
            .expires_at(created_at.saturating_add(secs(self.cfg.trust_for)))
            // From the same clock as `expires_at`, so the device lasts exactly `trust_for`.
            .created_at(Timestamp(created_at).to_laravel())
            .await?;
        Ok(format!("{user}:{token}"))
    }

    /// Whether a [`TRUST_COOKIE`] value lets `user` skip the challenge: it names `user`, its
    /// device is theirs, unexpired and not revoked. Marks the device used. Takes the value
    /// [`TwoFactor::trust`] returns, or one the toolkit signed (with
    /// [`TwoFactor::legacy_cookies`]).
    ///
    /// # Errors
    /// The database.
    pub async fn check(&self, user: i64, cookie: &str) -> Result<bool, Error> {
        let parsed = match cookie.split_once(':') {
            Some((owner, token)) => owner.parse::<i64>().ok().map(|owner| (owner, token.to_owned())),
            None => {
                self.legacy.as_ref().and_then(|k| k.verify::<(i64, String)>(TRUST_COOKIE, cookie, self.cfg.trust_for))
            }
        };
        let Some((_, token)) = parsed.filter(|(owner, token)| *owner == user && !token.is_empty()) else {
            return Ok(false);
        };
        let now = now();
        let done = TrustedDeviceRow::query()
            .filter(
                TrustedDeviceRow::token_hash.eq(hash_token(&token))
                    & TrustedDeviceRow::user_id.eq(user)
                    & TrustedDeviceRow::expires_at.gt(now),
            )
            .update()
            .last_used_at(Some(now))
            .await?;
        Ok(done > 0)
    }

    /// The user's trusted browsers, newest first.
    ///
    /// # Errors
    /// The database.
    pub async fn devices(&self, user: i64) -> Result<Vec<TrustedDevice>, Error> {
        let rows = TrustedDeviceRow::query()
            .filter(TrustedDeviceRow::user_id.eq(user))
            .order_by(TrustedDeviceRow::id.desc())
            .get()
            .await?;
        Ok(rows
            .into_iter()
            .map(|d| TrustedDevice {
                uuid: d.uuid,
                user_agent: d.user_agent,
                ip: d.ip,
                expires_at: d.expires_at,
                last_used_at: d.last_used_at,
                created_at: Timestamp::from(d.created_at).secs(),
            })
            .collect())
    }

    /// Stop trusting one of the user's browsers. `false` if it isn't theirs.
    ///
    /// # Errors
    /// The database.
    pub async fn revoke(&self, user: i64, device: Uuid) -> Result<bool, Error> {
        let done = TrustedDeviceRow::query()
            .filter(TrustedDeviceRow::user_id.eq(user) & TrustedDeviceRow::uuid.eq(device))
            .delete()
            .await?;
        Ok(done > 0)
    }

    async fn secret(&self, user: i64) -> Result<Option<SecretRow>, Error> {
        let row = TotpSecretRow::query().filter(TotpSecretRow::user_id.eq(user)).first().await?;
        Ok(row.map(|r| (r.secret_encrypted, r.confirmed_at, r.last_used_step)))
    }

    fn open(&self, user: i64, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.sealer.open(&purpose(user), sealed).ok_or(Error::Other(crate::Error::Crypto))
    }

    /// The time step `code` is valid for, within the skew window. Doesn't check replays.
    fn matching_step(&self, user: i64, sealed: &[u8], code: &str) -> Result<Option<i64>, Error> {
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if code.len() != DIGITS || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(None);
        }
        let totp = TOTP::new(Algorithm::SHA1, DIGITS, SKEW, STEP, self.open(user, sealed)?)
            .map_err(|_| Error::Other(crate::Error::Crypto))?;
        let current = u64::try_from(now()).unwrap_or(0) / STEP;
        // Newest first, so a code valid in two steps records the later one.
        let window = (current.saturating_sub(u64::from(SKEW))..=current + u64::from(SKEW)).rev();
        Ok(window
            .into_iter()
            .find(|s| ct_eq(totp.generate(s * STEP).as_bytes(), code.as_bytes()))
            .and_then(|s| i64::try_from(s).ok()))
    }

    /// A code for a newer step than the last one used, recorded in one statement.
    async fn check_totp(&self, user: i64, code: &str) -> Result<bool, Error> {
        let Some((sealed, Some(_), _)) = self.secret(user).await? else { return Ok(false) };
        let Some(step) = self.matching_step(user, &sealed, code)? else { return Ok(false) };
        let done = TotpSecretRow::query()
            .filter(
                TotpSecretRow::user_id.eq(user)
                    & TotpSecretRow::confirmed_at.is_not_null()
                    & (TotpSecretRow::last_used_step.is_null() | TotpSecretRow::last_used_step.lt(step)),
            )
            .update()
            .last_used_step(Some(step))
            .await?;
        Ok(done > 0)
    }

    async fn use_backup_code(&self, user: i64, code: &str) -> Result<bool, Error> {
        let done = BackupCodeRow::query()
            .filter(
                BackupCodeRow::user_id.eq(user)
                    & BackupCodeRow::code_hash.eq(hash_code(code))
                    & BackupCodeRow::used_at.is_null(),
            )
            .update()
            .used_at(Some(now()))
            .await?;
        Ok(done > 0)
    }

    /// A fresh set of backup codes, and their hashes to store.
    fn backup_code_set(&self) -> (Vec<String>, Vec<Vec<u8>>) {
        let codes: Vec<String> = (0..self.cfg.backup_codes).map(|_| backup_code()).collect();
        let hashes = codes.iter().map(|c| hash_code(c)).collect();
        (codes, hashes)
    }
}

/// Replace `user`'s backup codes with these hashes: one delete and one multi-row insert. Run it
/// inside a transaction (the old codes must not go without the new ones).
async fn replace_backup_codes(user: i64, hashes: Vec<Vec<u8>>) -> laravel::Result<()> {
    BackupCodeRow::query().filter(BackupCodeRow::user_id.eq(user)).delete().await?;
    let rows: Vec<db::Values> =
        hashes.into_iter().map(|code_hash| db::values! { user_id: user, code_hash: code_hash }).collect();
    db::table(BackupCodeRow::META.table).insert(rows).await?;
    Ok(())
}

/// The sealing purpose of a user's secret: it only opens for its own row.
fn purpose(user: i64) -> String {
    format!("factor2/totp:{user}")
}

fn now() -> i64 {
    // A clock set before 1970 reads as 0 rather than panicking.
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn secs(d: Duration) -> i64 {
    i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    // No secure fallback exists: guessable secrets or codes must not be issued.
    #[allow(clippy::expect_used, reason = "the OS random source failed; there is no safe fallback")]
    getrandom::fill(&mut b).expect("OS random source");
    b
}

/// 32 letters and digits without look-alikes (`l`, `o`, `0`, `1`).
const ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// `xxxxxxxxxx-xxxxxxxxxx`: 100 bits, like Fortify's two 10-character halves.
fn backup_code() -> String {
    let mut s: String = random::<20>().iter().map(|x| char::from(ALPHABET[usize::from(x & 31)])).collect();
    s.insert(10, '-');
    s
}

/// SHA-256 of a backup code, ignoring case, whitespace and dashes. Unsalted is fine: codes
/// are random with 100 bits.
fn hash_code(code: &str) -> Vec<u8> {
    let normal: String =
        code.chars().filter(|c| !c.is_whitespace() && *c != '-').flat_map(char::to_lowercase).collect();
    Sha256::digest(normal.as_bytes()).to_vec()
}

/// SHA-256 of a trusted-browser token (256 random bits), exactly as issued.
fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_codes_look_like_fortify_and_hash_loosely() {
        let c = backup_code();
        assert_eq!(c.len(), 21);
        assert_eq!(c.as_bytes()[10], b'-');
        assert!(c.bytes().filter(|&b| b != b'-').all(|b| ALPHABET.contains(&b)));
        assert_eq!(hash_code(&c), hash_code(&c.to_uppercase().replace('-', " ")));
        assert_ne!(backup_code(), c);
    }

    #[test]
    fn codes_compare_in_constant_time_by_value() {
        assert!(ct_eq(b"123456", b"123456"));
        assert!(!ct_eq(b"123456", b"123457"));
        assert!(!ct_eq(b"12345", b"123456"));
    }
}
