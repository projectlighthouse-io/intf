//! Access rule forms.

use laravel::validation::Validate;
use serde::Deserialize;

/// `POST /pools/{pool}/rules` and `PATCH …/rules/{rule}`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct AccessRule {
    /// e.g. "ssh from mac".
    #[validate(required.message("This field is required."), max_length(63).message("Must be at most 63 characters."))]
    pub name: String,
    /// Who starts the connection: `any`, `machine:<uuid>` or `label:<label>`.
    #[validate(required.message("This field is required."), max_length(80).message("Must be at most 80 characters."))]
    pub from: String,
    /// Who accepts it, written the same way.
    #[validate(required.message("This field is required."), max_length(80).message("Must be at most 80 characters."))]
    pub to: String,
    /// What is allowed: `domain::access::Protocol` as text (`tcp`, `udp`, `icmp`, `any`).
    pub protocol: String,
    /// e.g. `22, 8000-8100`; empty = every port.
    #[serde(default)]
    #[validate(max_length(200).message("Must be at most 200 characters."))]
    pub ports: String,
    /// Off rules allow nothing.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// `PATCH /pools/{pool}/access-mode`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct AccessModeChange {
    /// The new mode: `domain::access::AccessMode` as text.
    pub mode: String,
}
