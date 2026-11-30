//! Machine forms.

use serde::Deserialize;
use validate::Validate;

/// `PATCH /pools/{pool}/machines/{machine}`.
#[derive(Deserialize, Validate)]
pub struct EditMachine {
    /// Also its hostname.
    #[validate(required, max = 63)]
    pub name: String,
    /// Replaces all labels.
    #[serde(default)]
    #[validate(max = 20)]
    pub labels: Vec<String>,
    /// Free text.
    #[serde(default)]
    #[validate(nullable, max = 500)]
    pub note: Option<String>,
    /// Make it the hub (it needs a public IP).
    #[serde(default)]
    pub is_hub: bool,
}

/// `POST /pools/{pool}/machines/{machine}/pings`.
#[derive(Deserialize, Validate)]
pub struct NewPing {
    /// The machine to ping from (a uuid of this pool's machines).
    #[validate(required, max = 64)]
    pub from: String,
}
