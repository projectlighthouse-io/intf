//! Sign-up, sign-in and account forms.

use laravel::validation::Validate;
use serde::Deserialize;

/// Shortest password any config may allow. The real minimum is
/// `accounts.min_password_length` (12 unless a config lowers it), checked in the handlers.
pub const PASSWORD_FLOOR: usize = 8;

/// Longest password a form takes: hashing is deliberately slow, so unbounded input would be
/// a cheap way to burn CPU. A new password must also fit bcrypt's 72 bytes
/// ([`crate::config::AccountsConfig::check_password`]); an older, longer one still signs in.
pub const MAX_PASSWORD: usize = 128;

/// `POST /login`.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct Login {
    /// Sign-in address.
    #[validate(
        required.message("This field is required."),
        email.message("Must be a valid email address."),
        max_length(191).message("Must be at most 191 characters.")
    )]
    pub email: String,
    /// Password.
    #[validate(required.message("This field is required."), max_length(128).message("Must be at most 128 characters."))]
    pub password: String,
    /// "Keep me signed in".
    #[serde(default)]
    pub remember: bool,
}

/// `POST /register`.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct Register {
    /// Display name.
    #[validate(required.message("This field is required."), max_length(255).message("Must be at most 255 characters."))]
    pub name: String,
    /// Sign-in address.
    #[validate(
        required.message("This field is required."),
        email.message("Must be a valid email address."),
        max_length(191).message("Must be at most 191 characters.")
    )]
    pub email: String,
    /// Password.
    #[validate(
        required.message("This field is required."),
        min_length(8).message("Use at least 8 characters."),
        max_length(128).message("Must be at most 128 characters.")
    )]
    pub password: String,
    /// The terms checkbox.
    #[validate(accepted.message("Please accept the terms."))]
    #[serde(default)]
    pub terms: bool,
}

/// `POST /forgot-password`.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct ForgotPassword {
    /// Where to send the link.
    #[validate(
        required.message("This field is required."),
        email.message("Must be a valid email address."),
        max_length(191).message("Must be at most 191 characters.")
    )]
    pub email: String,
}

/// `POST /reset-password`.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct ResetPassword {
    /// From the link.
    #[validate(required.message("This field is required."))]
    pub token: String,
    /// From the link.
    #[validate(
        required.message("This field is required."),
        email.message("Must be a valid email address."),
        max_length(191).message("Must be at most 191 characters.")
    )]
    pub email: String,
    /// New password.
    #[validate(
        required.message("This field is required."),
        min_length(8).message("Use at least 8 characters."),
        max_length(128).message("Must be at most 128 characters.")
    )]
    pub password: String,
    /// Typed twice.
    #[validate(same(password).message("The passwords don't match."))]
    #[serde(default)]
    pub password_confirmation: String,
    /// Ignored, kept so older pages still submit: a reset always ends every other session.
    #[serde(default)]
    pub sign_out_others: bool,
}

/// `PATCH /account`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct UpdateProfile {
    /// Display name.
    #[validate(required.message("This field is required."), max_length(255).message("Must be at most 255 characters."))]
    pub name: String,
    /// A different address gets a verification link and switches once verified.
    #[validate(
        required.message("This field is required."),
        email.message("Must be a valid email address."),
        max_length(191).message("Must be at most 191 characters.")
    )]
    pub email: String,
}

/// `POST /account/password`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct ChangePassword {
    /// Current password.
    #[validate(required.message("This field is required."), max_length(128).message("Must be at most 128 characters."))]
    pub current_password: String,
    /// New password.
    #[validate(
        required.message("This field is required."),
        min_length(8).message("Use at least 8 characters."),
        max_length(128).message("Must be at most 128 characters.")
    )]
    pub password: String,
    /// Typed twice.
    #[validate(same(password).message("The passwords don't match."))]
    #[serde(default)]
    pub password_confirmation: String,
}

/// `POST /account/confirm-password` (sudo mode).
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct ConfirmPassword {
    /// Current password.
    #[validate(required.message("This field is required."), max_length(128).message("Must be at most 128 characters."))]
    pub password: String,
}

#[cfg(test)]
mod tests {
    #[test]
    fn limits_match_the_attributes() {
        // The attributes need literals; keep the constants in step.
        assert_eq!((super::PASSWORD_FLOOR, super::MAX_PASSWORD), (8, 128));
    }
}
