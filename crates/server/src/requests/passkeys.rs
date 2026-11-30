//! Passkey forms: the browser's `credential.toJSON()` plus a name.

use passkeys::{PublicKeyCredential, RegisterPublicKeyCredential};
use serde::Deserialize;
use validate::Validate;

/// A new passkey.
#[derive(Deserialize, Validate)]
pub struct AddPasskey {
    /// What it's called in the list, e.g. "MacBook Touch ID".
    #[validate(required, max = 100)]
    pub name: String,
    /// From `navigator.credentials.create`.
    pub credential: RegisterPublicKeyCredential,
}

/// A new name.
#[derive(Deserialize, Validate)]
pub struct RenamePasskey {
    /// What it's called in the list.
    #[validate(required, max = 100)]
    pub name: String,
}

/// A sign-in, second factor or confirmation with a passkey.
#[derive(Deserialize, Validate)]
pub struct UsePasskey {
    /// From `navigator.credentials.get`.
    pub credential: PublicKeyCredential,
    /// Second factor only: skip the two-factor challenge in this browser for a while.
    #[serde(default)]
    pub trust: bool,
}
