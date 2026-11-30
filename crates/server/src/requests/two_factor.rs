//! Two-factor forms.

use serde::Deserialize;
use validate::Validate;

/// The first code from the authenticator app, to turn two-factor on.
#[derive(Deserialize, Validate)]
pub struct ConfirmCode {
    /// Six digits.
    #[validate(required, max = 16)]
    pub code: String,
}

/// The sign-in challenge: an app code or a backup code.
#[derive(Deserialize, Validate)]
pub struct Challenge {
    /// Six digits from the app.
    #[validate(nullable, max = 16)]
    pub code: Option<String>,
    /// One of the backup codes.
    #[validate(nullable, max = 64)]
    pub backup_code: Option<String>,
    /// Skip the challenge in this browser for a while.
    #[serde(default)]
    pub trust_browser: bool,
}
