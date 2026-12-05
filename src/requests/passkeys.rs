//! Passkey forms: the browser's `credential.toJSON()` plus a name. The credentials arrive as
//! JSON and are read as webauthn-rs' types in the handlers (a body that doesn't parse is a
//! `400`, as before).

use laravel::validation::Validate;
use serde::Deserialize;

/// A new passkey.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct AddPasskey {
    /// What it's called in the list, e.g. "MacBook Touch ID".
    #[validate(required.message("This field is required."), max_length(100).message("Must be at most 100 characters."))]
    pub name: String,
    /// From `navigator.credentials.create`: a `RegisterPublicKeyCredential`.
    #[serde(default)]
    pub credential: serde_json::Value,
}

/// A new name.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct RenamePasskey {
    /// What it's called in the list.
    #[validate(required.message("This field is required."), max_length(100).message("Must be at most 100 characters."))]
    pub name: String,
}

/// A sign-in, second factor or confirmation with a passkey.
#[derive(Debug, Deserialize, Validate)]
#[validate(anyone)]
pub struct UsePasskey {
    /// From `navigator.credentials.get`: a `PublicKeyCredential`.
    #[serde(default)]
    pub credential: serde_json::Value,
    /// Second factor only: skip the two-factor challenge in this browser for a while.
    #[serde(default)]
    pub trust: bool,
}
