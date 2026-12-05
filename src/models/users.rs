//! `users` and what signs them in: `password_resets`, `email_verifications`,
//! `social_accounts`.

use domain::ids::UserUuid;
use laravel::{model::model, time::Timestamp};

use crate::users::User;

/// An account. `current_team_id` isn't here: it's `crates/identity`'s (teams).
#[model(table = "users")]
pub(crate) struct UserRow {
    pub id: i64,
    pub uuid: UserUuid,
    pub name: Option<String>,
    /// Compared without case (`COLLATE NOCASE` on SQLite, `CITEXT` on Postgres); a filter
    /// with a text value is case-sensitive on Postgres, so lookups compare `LOWER(email)`.
    pub email: String,
    pub password_hash: Option<String>,
    pub remember_token: Option<String>,
    /// Unix seconds.
    pub email_verified_at: Option<i64>,
    /// Unix seconds.
    pub password_changed_at: Option<i64>,
    pub created_at: Timestamp,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        Self {
            id: row.id,
            uuid: row.uuid,
            name: row.name,
            email: row.email,
            password_hash: row.password_hash,
            remember_token: row.remember_token,
            email_verified_at: row.email_verified_at,
            password_changed_at: row.password_changed_at,
        }
    }
}

/// A user's one open password reset: the SHA-256 of the token (lowercase hex).
#[model(table = "password_resets")]
pub(crate) struct PasswordResetRow {
    #[key]
    pub user_id: i64,
    pub token_hash: String,
    /// When the link was made; it expires and throttles from this.
    pub created_at: Timestamp,
}

/// A link that verifies an address: the user's own, or one they change to.
#[model(table = "email_verifications")]
pub(crate) struct EmailVerificationRow {
    pub id: i64,
    pub user_id: i64,
    pub email: String,
    /// SHA-256 of the token, raw bytes.
    pub token_hash: Vec<u8>,
    /// Unix seconds.
    pub expires_at: i64,
    /// Unix seconds; `None` until used.
    pub verified_at: Option<i64>,
    pub created_at: Timestamp,
}

/// A GitHub or Google account linked to a user.
#[model(table = "social_accounts")]
pub(crate) struct SocialAccountRow {
    pub id: i64,
    pub user_id: i64,
    /// `"github"` or `"google"`.
    pub provider: String,
    /// The provider's id for the user.
    pub provider_id: String,
    pub email: Option<String>,
    pub username: Option<String>,
    pub avatar_url: Option<String>,
    /// Unix seconds.
    pub last_used_at: Option<i64>,
    pub created_at: Timestamp,
}
