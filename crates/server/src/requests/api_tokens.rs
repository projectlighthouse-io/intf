//! API token forms.

use serde::Deserialize;
use validate::Validate;

use crate::api_tokens::Scope;

/// `POST /account/tokens`.
#[derive(Deserialize, Validate)]
pub struct NewApiToken {
    /// e.g. "cli-macbook".
    #[validate(required, max = 100)]
    pub name: String,
    /// At least one.
    #[validate(required)]
    pub scopes: Vec<Scope>,
    /// `None`: never expires.
    #[validate(nullable, between(1, 365))]
    pub expires_in_days: Option<u32>,
}
