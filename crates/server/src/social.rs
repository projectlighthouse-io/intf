//! How a GitHub or Google user becomes an intf user. Adapted from `art publish socialite`.
//!
//! An account already linked to the provider account signs in; a signed-in user gets it
//! linked; otherwise the same *verified* email is the same account; otherwise a new
//! account (without a password) is made, but only while sign-up is open.

use db::Uuid;
use socialite::SocialUser;

use crate::users::{User, UserStore};

/// Every column `User` reads, prefixed for the join.
const USER: &str = "u.id, u.uuid, u.name, u.email, u.password_hash, u.remember_token, u.email_verified_at, \
                    u.password_changed_at";

/// Why a provider sign-in produced no user.
#[derive(Debug)]
pub enum SocialError {
    /// The provider shares no email: sign in first, then connect it.
    NoEmail,
    /// The provider doesn't vouch for the email, so it proves nothing about who this is.
    UnverifiedEmail,
    /// No account has this email and sign-up is closed.
    RegistrationClosed,
    /// The database failed.
    Db(sqlx::Error),
}

impl From<sqlx::Error> for SocialError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

/// Why unlinking a provider was refused.
#[derive(Debug)]
pub enum UnlinkError {
    /// Not linked to this user.
    NotLinked,
    /// No password, no passkey and no other provider: unlinking would lock them out.
    LastSignIn,
    /// The database failed.
    Db(sqlx::Error),
}

impl From<sqlx::Error> for UnlinkError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

fn now() -> i64 {
    domain::time::Timestamp::now().secs()
}

impl UserStore {
    /// The user linked to this provider account.
    pub async fn by_social(&self, provider: &str, provider_id: &str) -> Result<Option<User>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {USER} \
             FROM users u \
             JOIN social_accounts s ON s.user_id = u.id \
             WHERE s.provider = $1 AND s.provider_id = $2"
            )))
            .bind(provider)
            .bind(provider_id)
            .fetch_optional(p)
            .await
        })
    }

    async fn link_social(&self, user_id: i64, social: &SocialUser) -> Result<(), sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query(
            "INSERT INTO social_accounts (user_id, provider, provider_id, email, username, avatar_url, last_used_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(user_id)
        .bind(social.provider)
        .bind(&social.id)
        .bind(social.email.as_deref())
        .bind(social.username.as_deref())
        .bind(social.avatar.as_deref())
        .bind(now())
        .execute(p)
        .await?;
            Ok(())
        })
    }

    /// Each sign-in refreshes what the provider reports.
    async fn touch_social(&self, social: &SocialUser) -> Result<(), sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query(
                "UPDATE social_accounts \
             SET email = $1, username = $2, avatar_url = $3, last_used_at = $4 \
             WHERE provider = $5 AND provider_id = $6",
            )
            .bind(social.email.as_deref())
            .bind(social.username.as_deref())
            .bind(social.avatar.as_deref())
            .bind(now())
            .bind(social.provider)
            .bind(&social.id)
            .execute(p)
            .await?;
            Ok(())
        })
    }

    /// The providers linked to a user.
    pub async fn social_providers(&self, user_id: i64) -> Result<Vec<String>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT provider FROM social_accounts WHERE user_id = $1 ORDER BY provider")
                .bind(user_id)
                .fetch_all(p)
                .await
        })
    }

    /// Unlink `provider`, unless it's the user's last way in. `passkeys` is how many
    /// passkeys they have.
    pub async fn unlink_social(&self, user: &User, provider: &str, passkeys: usize) -> Result<(), UnlinkError> {
        store::run!(&self.pool, |p| {
            let linked = self.social_providers(user.id).await?;
            if !linked.iter().any(|p| p == provider) {
                return Err(UnlinkError::NotLinked);
            }
            if user.password_hash.is_none() && passkeys == 0 && linked.len() == 1 {
                return Err(UnlinkError::LastSignIn);
            }
            sqlx::query("DELETE FROM social_accounts WHERE user_id = $1 AND provider = $2")
                .bind(user.id)
                .bind(provider)
                .execute(p)
                .await?;
            Ok(())
        })
    }

    /// The account for `social`, linking or creating it as the module docs say.
    /// `current` is the signed-in user; `open` is `[accounts] registration_open`.
    pub async fn find_or_create_social(
        &self,
        social: &SocialUser,
        current: Option<&User>,
        open: bool,
    ) -> Result<User, SocialError> {
        if let Some(user) = self.by_social(social.provider, &social.id).await? {
            self.touch_social(social).await?;
            return Ok(user);
        }
        if let Some(user) = current {
            self.link_social(user.id, social).await?;
            return Ok(user.clone());
        }
        let email = social.email.as_deref().ok_or(SocialError::NoEmail)?;
        // An email only identifies someone when the provider verified it: otherwise anyone
        // could claim your address there and sign in as you here.
        if social.email_verified != Some(true) {
            return Err(SocialError::UnverifiedEmail);
        }
        let user = match self.by_email(email).await? {
            Some(user) => user,
            None => self
                .create_social_if(social.name.as_deref().unwrap_or(email), email, open)
                .await?
                .ok_or(SocialError::RegistrationClosed)?,
        };
        self.link_social(user.id, social).await?;
        Ok(user)
    }

    /// A passwordless account with an already verified address, under the same rule as
    /// sign-up: only while open or before the first account.
    async fn create_social_if(&self, name: &str, email: &str, open: bool) -> Result<Option<User>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_as(
                "INSERT INTO users (uuid, name, email, email_verified_at) SELECT $1, $2, $3, $4 \
             WHERE $5 OR NOT EXISTS (SELECT 1 FROM users) \
             RETURNING id, uuid, name, email, password_hash, remember_token, email_verified_at, password_changed_at",
            )
            .bind(Uuid::<User>::new())
            .bind(name)
            .bind(email)
            .bind(now())
            .bind(open)
            .fetch_optional(p)
            .await
        })
    }
}
