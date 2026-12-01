//! Access rule forms.

use domain::access::{AccessMode, Protocol};
use serde::Deserialize;
use validate::Validate;

/// `POST /pools/{pool}/rules` and `PATCH …/rules/{rule}`.
#[derive(Deserialize, Validate)]
pub struct AccessRule {
    /// e.g. "ssh from mac".
    #[validate(required, max = 63)]
    pub name: String,
    /// Who starts the connection: `any`, `machine:<uuid>` or `label:<label>`.
    #[validate(required, max = 80)]
    pub from: String,
    /// Who accepts it, written the same way.
    #[validate(required, max = 80)]
    pub to: String,
    /// What is allowed.
    pub protocol: Protocol,
    /// e.g. `22, 8000-8100`; empty = every port.
    #[serde(default)]
    #[validate(max = 200)]
    pub ports: String,
    /// Off rules allow nothing.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// `PATCH /pools/{pool}/access-mode`.
#[derive(Deserialize, Validate)]
pub struct AccessModeChange {
    /// The new mode.
    pub mode: AccessMode,
}
