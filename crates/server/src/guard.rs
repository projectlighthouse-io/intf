//! Sign-in on Laravel's session guard, over our `users` table.
//!
//! [`Users`] is the guard's `UserProvider` and [`AuthUser`] its `Authenticatable` (registered
//! with `with_auth(|auth, _| auth.session::<Users>())` in [`crate::framework`]). Handlers take
//! `laravel::auth::Auth<AuthUser>` (or `Authenticated<AuthUser>`) and sign people in with
//! [`attempt`], or [`validate`] then [`login`] when a second factor comes between.
//!
//! Laravel's own `Auth::attempt`/`validate` only check bcrypt; ours also check the argon2
//! hashes the toolkit wrote ([`crate::passwords::check`]) and replace them with bcrypt.
//!
//! Laravel keeps a keyed fingerprint of [`Authenticatable::auth_password`] in the session and the
//! remember cookie, and ends both when it changes. [`AuthUser`] gives it none, so the fingerprint
//! is constant: sessions end as the toolkit ended them, explicitly. A password change or reset
//! deletes the user's other sessions ([`crate::sessions`]) and clears the remember token, and
//! the argon2 → bcrypt rehash at a carried-over user's first sign-in signs nobody out. Laravel
//! checks no passwords itself here ([`validate`] does).
//! "Remember me" is Laravel's `remember_web` cookie (400 days); its name is fixed in Laravel.

use laravel::{
    auth::{Auth, Authenticatable, UserProvider},
    hash::PasswordHash,
};

use crate::{
    passwords::{self, Check},
    users::{User, UserStore},
};

/// Laravel's "remember me" cookie (a constant in Laravel).
pub const REMEMBER_COOKIE: &str = "remember_web";

/// A user as Laravel's guard sees them. Dereferences to [`User`].
#[derive(Clone, Debug)]
pub struct AuthUser {
    /// The row.
    pub user: User,
}

impl From<User> for AuthUser {
    fn from(user: User) -> Self {
        Self { user }
    }
}

impl std::ops::Deref for AuthUser {
    type Target = User;

    fn deref(&self) -> &User {
        &self.user
    }
}

impl Authenticatable for AuthUser {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.user.id
    }

    /// None: see the module docs (the password fingerprint).
    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        self.user.remember_token.as_deref()
    }
}

/// The guard's user provider: the `users` table, through the app's pool (so it works once
/// [`crate::framework::mount`] has run).
#[derive(Clone, Copy, Debug, Default)]
pub struct Users;

impl Users {
    /// The users table of the running app.
    async fn store() -> laravel::Result<UserStore> {
        let app = crate::framework::state().await.ok_or_else(|| laravel::Error::new(503, Starting))?;
        Ok(UserStore { pool: app.pool })
    }
}

/// The app's state isn't mounted yet.
#[derive(Debug, thiserror::Error)]
#[error("starting")]
struct Starting;

impl UserProvider for Users {
    type User = AuthUser;

    async fn find(&self, id: &i64) -> laravel::Result<Option<AuthUser>> {
        Ok(Self::store().await?.by_id(*id).await?.map(AuthUser::from))
    }

    /// By email, ignoring case and surrounding spaces.
    async fn find_for_login(&self, email: &str) -> laravel::Result<Option<AuthUser>> {
        Ok(Self::store().await?.by_email(email.trim()).await?.map(AuthUser::from))
    }

    async fn update_password(&self, user: &AuthUser, password: &PasswordHash) -> laravel::Result<()> {
        Ok(Self::store().await?.store_password_hash(user.id, password.as_str()).await?)
    }

    async fn update_remember_token(&self, user: &AuthUser, token: &str) -> laravel::Result<()> {
        Ok(Self::store().await?.store_remember_token(user.id, token).await?)
    }
}

/// A bcrypt hash with today's rounds, checked when there's no account, so that takes as long.
static DUMMY: tokio::sync::OnceCell<PasswordHash> = tokio::sync::OnceCell::const_new();

/// The user with `email` whose password is `password`, without signing them in (the password
/// step before a second factor). A toolkit argon2 hash, or a bcrypt hash with other rounds, is
/// replaced with today's bcrypt, and the user returned has the new hash. `None` for an unknown
/// email, a user without a password, or a wrong password; an unknown email takes as long as a
/// wrong password.
///
/// # Errors
/// The database, or hashing.
pub async fn validate(email: &str, password: &str) -> laravel::Result<Option<AuthUser>> {
    let users = Users;
    let user = users.find_for_login(email).await?;
    let Some(hash) = user.as_ref().and_then(|u| u.password_hash.clone()) else {
        // The time a check takes, so a missing account doesn't answer faster.
        let dummy = DUMMY.get_or_try_init(|| laravel::hash::make("intf: nobody has this password")).await?;
        laravel::hash::check(password, dummy).await;
        return Ok(None);
    };
    let (Check::Match { rehash }, Some(user)) = (passwords::check(password, &hash).await, user) else {
        return Ok(None);
    };
    // bcrypt reads 72 bytes at most: a longer password keeps its argon2 hash.
    if rehash && password.len() <= laravel::hash::MAX_PASSWORD_BYTES {
        let new = laravel::hash::make(password).await?;
        users.update_password(&user, &new).await?;
        return users.find(&user.id).await;
    }
    Ok(Some(user))
}

/// Sign `user` in: a new session id, the user in the session, and with `remember` the
/// `remember_web` cookie (the user's remember token, made if they have none).
///
/// # Errors
/// The session can't be regenerated or the token stored.
pub async fn login(auth: &Auth<AuthUser>, user: &AuthUser, remember: bool) -> laravel::Result<()> {
    auth.login(user).remember(remember).await
}

/// [`validate`], then [`login`]. `None` (nobody signed in) when the email and password don't
/// match.
///
/// # Errors
/// As [`validate`] and [`login`].
pub async fn attempt(
    auth: &Auth<AuthUser>,
    email: &str,
    password: &str,
    remember: bool,
) -> laravel::Result<Option<AuthUser>> {
    let Some(user) = validate(email, password).await? else { return Ok(None) };
    login(auth, &user, remember).await?;
    Ok(Some(user))
}
