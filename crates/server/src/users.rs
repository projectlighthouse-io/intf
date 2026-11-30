//! Users, as the toolkit's `auth` crate sees them: the store behind login, "remember
//! me", password resets and email verification. Adapted from `art publish auth`.

use db::{Db, Uuid};
use serde::Serialize;

use crate::state::Primary;

/// Every column `User` reads.
const USER: &str = "id, uuid, name, email, password_hash, remember_token, email_verified_at, password_changed_at";

/// A user account. Serializes as `{ uuid, name, email }` only: the internal id and
/// the secrets never leave the server.
#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct User {
    /// Internal id.
    #[serde(skip)]
    pub id: i64,
    /// Public id.
    pub uuid: Uuid<User>,
    /// Display name.
    pub name: Option<String>,
    /// Sign-in address. Compared without case (`COLLATE NOCASE`).
    pub email: String,
    /// Argon2id; `None` for accounts that sign in with a passkey or provider only.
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

/// Where sessions live, for "Browsers & devices".
pub type Sessions = session::SqliteStore;

/// The users table.
#[derive(Clone)]
pub struct UserStore {
    /// The database.
    pub db: Db<Primary>,
}

impl UserStore {
    /// The sessions table, to list and end a user's sessions.
    pub fn sessions(&self) -> Sessions {
        Sessions::new(self.db.pool().clone())
    }

    /// Insert a user if sign-up is `open`, or if no account exists yet. `None` when
    /// refused. One statement, so two people racing for the first account can't both
    /// get one. The unique index on `email` rejects duplicates (any case).
    pub async fn create_if(
        &self,
        name: &str,
        email: &str,
        password_hash: &str,
        open: bool,
    ) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as(&format!(
            "INSERT INTO users (uuid, name, email, password_hash) SELECT $1, $2, $3, $4 \
             WHERE $5 OR NOT EXISTS (SELECT 1 FROM users) \
             RETURNING {USER}"
        ))
        .bind(Uuid::<User>::new())
        .bind(name)
        .bind(email)
        .bind(password_hash)
        .bind(open)
        .fetch_optional(self.db.pool())
        .await
    }

    /// The user with this address, ignoring case.
    pub async fn by_email(&self, email: &str) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as(&format!("SELECT {USER} FROM users WHERE email = $1"))
            .bind(email)
            .fetch_optional(self.db.pool())
            .await
    }

    /// Whether any account exists. Before the first one, sign-up is open.
    pub async fn any(&self) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)").fetch_one(self.db.pool()).await
    }

    /// Change the display name.
    pub async fn set_name(&self, id: i64, name: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET name = $1 WHERE id = $2").bind(name).bind(id).execute(self.db.pool()).await?;
        Ok(())
    }

    /// Record that the password just changed.
    pub async fn password_changed(&self, id: i64, at: i64) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET password_changed_at = $1 WHERE id = $2")
            .bind(at)
            .bind(id)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }
}

impl auth::Provider for UserStore {
    type User = User;
    type Id = i64;

    async fn find(&self, id: i64) -> Result<Option<User>, auth::Error> {
        Ok(sqlx::query_as(&format!("SELECT {USER} FROM users WHERE id = $1"))
            .bind(id)
            .fetch_optional(self.db.pool())
            .await?)
    }

    fn id(&self, user: &User) -> i64 {
        user.id
    }
}

/// Sign-in with email and password.
impl auth::Credentials for UserStore {
    async fn by_login(&self, email: &str) -> Result<Option<User>, auth::Error> {
        Ok(self.by_email(email.trim()).await?)
    }

    fn password_hash(&self, user: &User) -> Option<String> {
        user.password_hash.clone()
    }

    async fn set_password_hash(&self, id: i64, hash: String) -> Result<(), auth::Error> {
        sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
            .bind(hash)
            .bind(id)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }
}

/// "Keep me signed in".
impl auth::Remember for UserStore {
    fn remember_token(&self, user: &User) -> Option<String> {
        user.remember_token.clone()
    }

    async fn set_remember_token(&self, id: i64, token: Option<String>) -> Result<(), auth::Error> {
        sqlx::query("UPDATE users SET remember_token = $1 WHERE id = $2")
            .bind(token)
            .bind(id)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }
}

/// "Forgot password": one hashed token per user.
impl auth::Resets for UserStore {
    async fn store_reset(&self, id: i64, hash: String, created_at: i64) -> Result<(), auth::Error> {
        let mut tx = self.db.pool().begin().await?;
        sqlx::query("DELETE FROM password_resets WHERE user_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO password_resets (user_id, token_hash, created_at) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(hash)
            .bind(created_at)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn find_reset(&self, id: i64) -> Result<Option<(String, i64)>, auth::Error> {
        Ok(sqlx::query_as("SELECT token_hash, created_at FROM password_resets WHERE user_id = $1")
            .bind(id)
            .fetch_optional(self.db.pool())
            .await?)
    }

    async fn delete_reset(&self, id: i64) -> Result<(), auth::Error> {
        sqlx::query("DELETE FROM password_resets WHERE user_id = $1").bind(id).execute(self.db.pool()).await?;
        Ok(())
    }
}

/// Email verification, also for changing the address.
impl auth::Verifications for UserStore {
    fn email(&self, user: &User) -> String {
        user.email.clone()
    }

    fn email_verified_at(&self, user: &User) -> Option<i64> {
        user.email_verified_at
    }

    async fn store_verification(&self, link: auth::NewVerification<i64>) -> Result<(), auth::Error> {
        let mut tx = self.db.pool().begin().await?;
        // One open link per user: a new one replaces any older one.
        sqlx::query("DELETE FROM email_verifications WHERE user_id = $1 AND verified_at IS NULL")
            .bind(link.user)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO email_verifications (user_id, email, token_hash, expires_at, created_at) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(link.user)
        .bind(link.email)
        .bind(link.token_hash)
        .bind(link.expires_at)
        .bind(link.created_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn last_verification_at(&self, id: i64) -> Result<Option<i64>, auth::Error> {
        Ok(sqlx::query_scalar("SELECT MAX(created_at) FROM email_verifications WHERE user_id = $1")
            .bind(id)
            .fetch_one(self.db.pool())
            .await?)
    }

    async fn verification_by_token(&self, hash: &[u8]) -> Result<Option<auth::Verification<i64>>, auth::Error> {
        let row: Option<(i64, i64, String, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, user_id, email, expires_at, verified_at FROM email_verifications WHERE token_hash = $1",
        )
        .bind(hash)
        .fetch_optional(self.db.pool())
        .await?;
        Ok(row.map(|(id, user, email, expires_at, verified_at)| auth::Verification {
            id,
            user,
            email,
            expires_at,
            verified_at,
        }))
    }

    async fn complete_verification(&self, link: i64, user: i64, email: &str, now: i64) -> Result<bool, auth::Error> {
        let mut tx = self.db.pool().begin().await?;
        let used = sqlx::query("UPDATE email_verifications SET verified_at = $1 WHERE id = $2 AND verified_at IS NULL")
            .bind(now)
            .bind(link)
            .execute(&mut *tx)
            .await?;
        if used.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE users SET email = $1, email_verified_at = $2 WHERE id = $3")
            .bind(email)
            .bind(now)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }
}
