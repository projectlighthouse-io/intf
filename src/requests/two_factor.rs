//! Two-factor forms.

use laravel::validation::Validate;
use serde::Deserialize;

/// The first code from the authenticator app, to turn two-factor on.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct ConfirmCode {
    /// Six digits.
    #[validate(required.message("This field is required."), max_length(16).message("Must be at most 16 characters."))]
    pub code: String,
}

/// The sign-in challenge: an app code or a backup code.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct Challenge {
    /// Six digits from the app.
    #[serde(default)]
    #[validate(max_length(16).message("Must be at most 16 characters."))]
    pub code: Option<String>,
    /// One of the backup codes.
    #[serde(default)]
    #[validate(max_length(64).message("Must be at most 64 characters."))]
    pub backup_code: Option<String>,
    /// Skip the challenge in this browser for a while.
    #[serde(default)]
    pub trust_browser: bool,
}
