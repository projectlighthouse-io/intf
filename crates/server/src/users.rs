//! Users: the store behind sign-in, "remember me", password resets and email verification.
//! Adapted from `art publish auth`; the reset and verification rules are the toolkit's.

use std::time::Duration;

use domain::{ids::UserUuid, time::Timestamp};
use laravel::{
    db,
    model::{create, row, update},
};
use serde::Serialize;

use crate::models::{EmailVerificationRow, PasswordResetRow, UserRow};

/// A user account. Serializes as `{ uuid, name, email }` only: the internal id and
/// the secrets never leave the server.
#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct User {
    /// Internal id.
    #[serde(skip)]
    pub id: i64,
    /// Public id.
    pub uuid: UserUuid,
    /// Display name.
    pub name: Option<String>,
    /// Sign-in address. Compared without case (`COLLATE NOCASE`).
    pub email: String,
    /// bcrypt (argon2 from before the switch); `None` for accounts that sign in with a passkey or provider only.
    #[serde(skip)]
    pub password_hash: Option<String>,
    /// "Remember me" token.
    #[serde(skip)]
    pub remember_token: Option<String>,
    /// Unix seconds; `None` until the address is verified.
    #[serde(skip)]
    pub email_verified_at: Option<i64>,
    /// Unix seconds; `None` if never changed since sign-up.
    #[serde(skip)]
    pub password_changed_at: Option<i64>,
}

impl std::fmt::Debug for User {
    /// Never prints the hashes or tokens.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("User").field("id", &self.id).field("uuid", &self.uuid).finish_non_exhaustive()
    }
}

/// The users table.
#[derive(Clone)]
pub struct UserStore {
    /// The database.
    pub pool: store::Pool,
}

impl UserStore {
    /// Insert a user if sign-up is `open`, or if no account exists yet. `None` when
    /// refused. The unique index on `email` rejects duplicates (any case).
    ///
    /// # Errors
    /// The database; a taken email is a unique violation ([`is_unique_violation`]).
    pub async fn create_if(
        &self,
        name: &str,
        email: &str,
        password_hash: &str,
        open: bool,
    ) -> laravel::Result<Option<User>> {
        let postgres = self.pool.is_postgres();
        first_account_rule(postgres, open, async move || {
            create!(UserRow { uuid: UserUuid::new(), name: Some(name), email, password_hash: Some(password_hash) })
                .await
        })
        .await
    }

    /// The user with this address, ignoring case.
    ///
    /// # Errors
    /// The database.
    pub async fn by_email(&self, email: &str) -> laravel::Result<Option<User>> {
        let row = UserRow::query().filter(db::raw!("LOWER(email) = LOWER({email})")).first().await?;
        Ok(row.map(User::from))
    }

    /// The user with this internal id.
    ///
    /// # Errors
    /// The database.
    pub async fn by_id(&self, id: i64) -> laravel::Result<Option<User>> {
        Ok(UserRow::query().find(id).await?.map(User::from))
    }

    /// Store a new password hash (a rehash, or a changed password).
    ///
    /// # Errors
    /// The database.
    pub async fn store_password_hash(&self, id: i64, hash: &str) -> laravel::Result<()> {
        update!(UserRow::query().filter(UserRow::id.eq(id)) { password_hash: Some(hash) }).await?;
        Ok(())
    }

    /// Store a new "remember me" token.
    ///
    /// # Errors
    /// The database.
    pub async fn store_remember_token(&self, id: i64, token: &str) -> laravel::Result<()> {
        update!(UserRow::query().filter(UserRow::id.eq(id)) { remember_token: Some(token) }).await?;
        Ok(())
    }

    /// Whether any account exists. Before the first one, sign-up is open.
    ///
    /// # Errors
    /// The database.
    pub async fn any(&self) -> laravel::Result<bool> {
        UserRow::query().exists().await
    }

    /// Change the display name.
    ///
    /// # Errors
    /// The database.
    pub async fn set_name(&self, id: i64, name: &str) -> laravel::Result<()> {
        update!(UserRow::query().filter(UserRow::id.eq(id)) { name: Some(name) }).await?;
        Ok(())
    }

    /// Record that the password just changed.
    ///
    /// # Errors
    /// The database.
    pub async fn password_changed(&self, id: i64, at: i64) -> laravel::Result<()> {
        update!(UserRow::query().filter(UserRow::id.eq(id)) { password_changed_at: Some(at) }).await?;
        Ok(())
    }
}

/// How long a reset link works.
pub const RESET_EXPIRES: Duration = Duration::from_secs(60 * 60);
/// How often a user can be sent a new reset link.
pub const RESET_THROTTLE: Duration = Duration::from_secs(60);
/// How long a verification link works.
pub const VERIFY_EXPIRES: Duration = Duration::from_secs(60 * 60);
/// How often a user can be sent a new verification link.
pub const VERIFY_THROTTLE: Duration = Duration::from_secs(60);

fn now() -> i64 {
    domain::time::Timestamp::now().secs()
}

fn secs(d: Duration) -> i64 {
    i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
}

/// 32 random bytes, base64url: a token for a link or a cookie.
pub fn random_token() -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut b = [0u8; 32];
    // No secure fallback exists: a guessable token must not be issued.
    #[allow(clippy::expect_used, reason = "the OS random source failed; there is no safe fallback")]
    getrandom::fill(&mut b).expect("OS random source");
    URL_SAFE_NO_PAD.encode(b)
}

/// SHA-256 of `token`, lowercase hex: how reset tokens and API tokens are stored.
pub fn hash_token(token: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Why a reset step failed.
#[derive(Debug, thiserror::Error)]
pub enum ResetError {
    /// No user has that address. Answer as for success, so the form doesn't reveal who has
    /// an account.
    #[error("no user with that address")]
    UnknownUser,
    /// A link was made less than [`RESET_THROTTLE`] ago.
    #[error("a reset link was sent moments ago")]
    Throttled,
    /// The token is wrong, used or older than [`RESET_EXPIRES`].
    #[error("this password reset token is invalid")]
    InvalidToken,
    /// The database, or hashing.
    #[error("password reset failed: {0}")]
    Other(String),
}

impl From<laravel::Error> for ResetError {
    fn from(e: laravel::Error) -> Self {
        Self::Other(e.to_string())
    }
}

/// Why a verification step failed.
#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    /// The current address is already verified (and no new one was given).
    #[error("the email address is already verified")]
    AlreadyVerified,
    /// A link was made less than [`VERIFY_THROTTLE`] ago; try again after this long.
    #[error("a verification link was sent moments ago")]
    Throttled(Duration),
    /// Another account has this address.
    #[error("the email address is taken")]
    EmailTaken,
    /// The token is wrong, used, or older than [`VERIFY_EXPIRES`].
    #[error("this verification link is invalid or has expired")]
    InvalidToken,
    /// The database.
    #[error("email verification failed: {0}")]
    Other(laravel::Error),
}

impl From<laravel::Error> for VerifyError {
    fn from(e: laravel::Error) -> Self {
        Self::Other(e)
    }
}

/// "Forgot password" (one hashed token per user, `password_resets`) and email verification
/// (`email_verifications`, also for changing the address): the toolkit's rules, on the same
/// tables.
impl UserStore {
    /// A reset token for the account with `email`. Returns the user (to address the mail) and
    /// the plain token for the link; only its hash is stored, replacing any older one.
    ///
    /// # Errors
    /// [`ResetError::UnknownUser`], [`ResetError::Throttled`] (one link a minute), the database.
    pub async fn reset_link_token(&self, email: &str) -> Result<(User, String), ResetError> {
        let user = self.by_email(email.trim()).await?.ok_or(ResetError::UnknownUser)?;
        let now = now();
        if let Some((_, created)) = self.find_reset(user.id).await?
            && now - created < secs(RESET_THROTTLE)
        {
            return Err(ResetError::Throttled);
        }
        let token = random_token();
        // One row per user (its key): a new token replaces the old one in one statement.
        PasswordResetRow::upsert(
            row!([PasswordResetRow {
                user_id: user.id,
                token_hash: hash_token(&token),
                created_at: Timestamp(now).to_laravel(),
            }]),
            [PasswordResetRow::user_id],
            (PasswordResetRow::token_hash, PasswordResetRow::created_at),
        )
        .await?;
        Ok((user, token))
    }

    async fn find_reset(&self, id: i64) -> laravel::Result<Option<(String, i64)>> {
        let row = PasswordResetRow::query().find(id).await?;
        Ok(row.map(|r| (r.token_hash, Timestamp::from(r.created_at).secs())))
    }

    /// Set `hash` (made from the new password) as the password of the account with `email` if
    /// `token` is its current, unexpired reset token. The token is used up. Returns the user.
    ///
    /// # Errors
    /// [`ResetError::InvalidToken`] (also for an unknown address), the database.
    pub async fn reset_password(&self, email: &str, token: &str, hash: &str) -> Result<User, ResetError> {
        let user = self.by_email(email.trim()).await?.ok_or(ResetError::InvalidToken)?;
        let stored = self.find_reset(user.id).await?;
        let fresh = |created: i64| now() - created < secs(RESET_EXPIRES);
        let given = hash_token(token);
        if !stored.is_some_and(|(hash, created)| constant_time_eq(hash.as_bytes(), given.as_bytes()) && fresh(created))
        {
            return Err(ResetError::InvalidToken);
        }
        self.store_password_hash(user.id, hash).await?;
        PasswordResetRow::query().filter(PasswordResetRow::user_id.eq(user.id)).delete().await?;
        Ok(user)
    }

    /// Clear the "remember me" token: every remember cookie stops working.
    ///
    /// # Errors
    /// The database.
    pub async fn forget_remember_token(&self, id: i64) -> laravel::Result<()> {
        forget_remember_token(id).await
    }

    /// When the user's newest verification link was made (unix seconds).
    ///
    /// # Errors
    /// The database.
    pub async fn last_verification_at(&self, id: i64) -> laravel::Result<Option<i64>> {
        let last: Option<laravel::time::Timestamp> = EmailVerificationRow::query()
            .filter(EmailVerificationRow::user_id.eq(id))
            .max(EmailVerificationRow::created_at)
            .await?;
        Ok(last.map(|at| Timestamp::from(at).secs()))
    }

    /// A verification link token for `user`: for their current address, or with `new_email`
    /// for an address to change to (it replaces the current one only once verified). Returns
    /// the plain token; send the mail to the address being verified. At most one link per
    /// [`VERIFY_THROTTLE`]; a new link replaces the user's older unused one.
    ///
    /// # Errors
    /// [`VerifyError::AlreadyVerified`], [`VerifyError::EmailTaken`], [`VerifyError::Throttled`],
    /// the database.
    pub async fn verification_token(&self, user: &User, new_email: Option<&str>) -> Result<String, VerifyError> {
        let email = match new_email.map(str::trim) {
            Some(new) => {
                if self.by_email(new).await?.is_some_and(|other| other.id != user.id) {
                    return Err(VerifyError::EmailTaken);
                }
                new.to_owned()
            }
            None if user.email_verified_at.is_some() => return Err(VerifyError::AlreadyVerified),
            None => user.email.clone(),
        };
        let now = now();
        if let Some(last) = self.last_verification_at(user.id).await? {
            let wait = secs(VERIFY_THROTTLE) - (now - last);
            if wait > 0 {
                return Err(VerifyError::Throttled(Duration::from_secs(u64::try_from(wait).unwrap_or(1))));
            }
        }
        let token = random_token();
        let hash = verification_hash(&token);
        let user = user.id;
        db::transaction(async move |_| {
            // One open link per user: a new one replaces any older one.
            EmailVerificationRow::query()
                .filter(EmailVerificationRow::user_id.eq(user) & EmailVerificationRow::verified_at.is_null())
                .delete()
                .await?;
            create!(EmailVerificationRow {
                user_id: user,
                email: &email,
                token_hash: hash,
                expires_at: now + secs(VERIFY_EXPIRES),
                created_at: Timestamp(now).to_laravel(),
            })
            .await?;
            Ok(())
        })
        .await?;
        Ok(token)
    }

    /// Follow a verification link: the address is verified (and becomes the user's email, for
    /// a change of address). Works without being signed in: the token is the proof. Returns
    /// the user.
    ///
    /// # Errors
    /// [`VerifyError::InvalidToken`] (wrong, used or expired), [`VerifyError::EmailTaken`],
    /// the database.
    pub async fn verify_email(&self, token: &str) -> Result<User, VerifyError> {
        let hash = verification_hash(token);
        let link = EmailVerificationRow::query().filter(EmailVerificationRow::token_hash.eq(hash)).first().await?;
        let Some(link) = link.filter(|l| l.verified_at.is_none() && l.expires_at > now()) else {
            return Err(VerifyError::InvalidToken);
        };
        let user = self.by_id(link.user_id).await?.ok_or(VerifyError::InvalidToken)?;
        if self.by_email(&link.email).await?.is_some_and(|other| other.id != user.id) {
            return Err(VerifyError::EmailTaken);
        }
        let used = complete_verification(link.id, user.id, link.email, now()).await?;
        if !used {
            return Err(VerifyError::InvalidToken);
        }
        self.by_id(user.id).await?.ok_or(VerifyError::InvalidToken)
    }
}

/// Clear `user`'s "remember me" token.
pub(crate) async fn forget_remember_token(user: i64) -> laravel::Result<()> {
    update!(UserRow::query().filter(UserRow::id.eq(user)) { remember_token: None::<&str> }).await?;
    Ok(())
}

/// Run `create` (one new account) only if sign-up is `open` or no account exists yet; `None`
/// when refused. Check and create are one transaction behind the store's write lock, so two
/// people racing for the first account can't both get one: on Postgres the second waits for
/// the first to commit and then sees its account; on SQLite the second one's write fails
/// (`SQLITE_BUSY`) and the transaction starts again, this time seeing it.
pub(crate) async fn first_account_rule<F>(postgres: bool, open: bool, create: F) -> laravel::Result<Option<User>>
where
    F: AsyncFnOnce() -> laravel::Result<UserRow> + Clone,
{
    db::transaction_with_attempts(3, async move |_| {
        store::write_lock(postgres).await?;
        if !open && UserRow::query().exists().await? {
            return Ok(None);
        }
        Ok(Some(User::from(create().await?)))
    })
    .await
}

/// Whether `e` is a unique-constraint violation (a taken email).
pub fn is_unique_violation(e: &laravel::Error) -> bool {
    e.downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
}

/// In one transaction: mark the link used (only if unused), set the user's email and
/// `email_verified_at`. `false` if the link was already used.
async fn complete_verification(link: i64, user: i64, email: String, now: i64) -> laravel::Result<bool> {
    db::transaction(async move |_| {
        let used = update!(
            EmailVerificationRow::query()
                .filter(EmailVerificationRow::id.eq(link) & EmailVerificationRow::verified_at.is_null())
            { verified_at: Some(now) }
        )
        .await?;
        if used == 0 {
            return Ok(false);
        }
        update!(UserRow::query().filter(UserRow::id.eq(user)) { email: &email, email_verified_at: Some(now) }).await?;
        Ok(true)
    })
    .await
}

/// SHA-256 of a verification token, as stored (raw bytes).
fn verification_hash(token: &str) -> Vec<u8> {
    use sha2::Digest;
    sha2::Sha256::digest(token.as_bytes()).to_vec()
}

/// Equal bytes, in time that depends only on the lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
