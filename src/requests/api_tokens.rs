//! API token forms.

use laravel::validation::Validate;
use serde::Deserialize;

/// `POST /account/tokens`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct NewApiToken {
    /// e.g. "cli-macbook".
    #[validate(required.message("This field is required."), max_length(100).message("Must be at most 100 characters."))]
    pub name: String,
    /// At least one: `crate::api_tokens::Scope`s as text.
    #[validate(required.message("This field is required."))]
    pub scopes: Vec<String>,
    /// `None`: never expires.
    #[validate(between(1, 365).message("Must be between 1 and 365."))]
    pub expires_in_days: Option<u32>,
}
