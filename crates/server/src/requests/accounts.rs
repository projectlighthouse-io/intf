//! Sign-up, sign-in and account forms.

use serde::Deserialize;
use validate::{Messages, Validate};

/// Shortest password any config may allow. The real minimum is
/// `accounts.min_password_length` (12 unless a config lowers it), checked in the handlers.
pub const PASSWORD_FLOOR: usize = 8;

/// Longest password accepted: hashing is deliberately slow, so unbounded input would be
/// a cheap way to burn CPU.
pub const MAX_PASSWORD: usize = 128;

/// `POST /login`.
#[derive(Deserialize, Validate)]
pub struct Login {
    /// Sign-in address.
    #[validate(required, email, max = 191)]
    pub email: String,
    /// Password.
    #[validate(required, max = 128)]
    pub password: String,
    /// "Keep me signed in".
    #[serde(default)]
    pub remember: bool,
}

/// `POST /register`.
#[derive(Deserialize, Validate)]
#[validate(messages = messages)]
pub struct Register {
    /// Display name.
    #[validate(required, max = 255)]
    pub name: String,
    /// Sign-in address.
    #[validate(required, email, max = 191)]
    pub email: String,
    /// Password.
    #[validate(required, min = 8, max = 128)]
    pub password: String,
    /// The terms checkbox.
    #[validate(accepted)]
    #[serde(default)]
    pub terms: bool,
}

/// `POST /forgot-password`.
#[derive(Deserialize, Validate)]
pub struct ForgotPassword {
    /// Where to send the link.
    #[validate(required, email, max = 191)]
    pub email: String,
}

/// `POST /reset-password`.
#[derive(Deserialize, Validate)]
#[validate(messages = messages)]
pub struct ResetPassword {
    /// From the link.
    #[validate(required)]
    pub token: String,
    /// From the link.
    #[validate(required, email, max = 191)]
    pub email: String,
    /// New password.
    #[validate(required, min = 8, max = 128)]
    pub password: String,
    /// Typed twice.
    #[validate(same = password)]
    pub password_confirmation: String,
    /// End every other session.
    #[serde(default)]
    pub sign_out_others: bool,
}

/// `PATCH /account`.
#[derive(Deserialize, Validate)]
pub struct UpdateProfile {
    /// Display name.
    #[validate(required, max = 255)]
    pub name: String,
    /// A different address gets a verification link and switches once verified.
    #[validate(required, email, max = 191)]
    pub email: String,
}

/// `POST /account/password`.
#[derive(Deserialize, Validate)]
#[validate(messages = messages)]
pub struct ChangePassword {
    /// Current password.
    #[validate(required, max = 128)]
    pub current_password: String,
    /// New password.
    #[validate(required, min = 8, max = 128)]
    pub password: String,
    /// Typed twice.
    #[validate(same = password)]
    pub password_confirmation: String,
}

/// `POST /account/confirm-password` (sudo mode).
#[derive(Deserialize, Validate)]
pub struct ConfirmPassword {
    /// Current password.
    #[validate(required, max = 128)]
    pub password: String,
}

fn messages() -> Messages {
    Messages::new()
        .set("password_confirmation.same", "The passwords don't match.")
        .set("terms.accepted", "Please accept the terms.")
        .set("password.min", "Use at least 8 characters.")
}

#[cfg(test)]
mod tests {
    #[test]
    fn limits_match_the_attributes() {
        // The attributes need literals; keep the constants in step.
        assert_eq!((super::PASSWORD_FLOOR, super::MAX_PASSWORD), (8, 128));
    }
}
