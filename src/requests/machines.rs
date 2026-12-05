//! Machine forms.

use laravel::validation::Validate;
use serde::Deserialize;

/// `PATCH /pools/{pool}/machines/{machine}`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct EditMachine {
    /// Also its hostname.
    #[validate(required.message("This field is required."), max_length(63).message("Must be at most 63 characters."))]
    pub name: String,
    /// Replaces all labels.
    #[serde(default)]
    #[validate(max_items(20).message("Must have at most 20 items."))]
    pub labels: Vec<String>,
    /// Free text.
    #[serde(default)]
    #[validate(max_length(500).message("Must be at most 500 characters."))]
    pub note: Option<String>,
    /// Make it the hub (it needs a public IP).
    #[serde(default)]
    pub is_hub: bool,
}

/// `POST /pools/{pool}/machines/{machine}/pings`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct NewPing {
    /// The machine to ping from (a uuid of this pool's machines).
    #[validate(required.message("This field is required."), max_length(64).message("Must be at most 64 characters."))]
    pub from: String,
}
