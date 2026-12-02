//! Pool and join-token forms. Numbers the form sends as text are parsed by the handlers.

use laravel::validation::Validate;
use serde::Deserialize;

/// `POST /pools`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct NewPool {
    /// Display name, e.g. "Sam's home".
    #[validate(required.message("This field is required."), max_length(80).message("Must be at most 80 characters."))]
    pub name: String,
    /// Free text.
    #[serde(default)]
    #[validate(max_length(500).message("Must be at most 500 characters."))]
    pub description: Option<String>,
    /// A network to use, e.g. `10.80.1.0/24`. Empty: the next free /24 of the team's range.
    #[serde(default)]
    #[validate(max_length(43).message("Must be at most 43 characters."))]
    pub mesh_cidr: Option<String>,
}

/// `PATCH /pools/{pool}/settings`. Numbers arrive as text from the form.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct PoolSettings {
    /// Display name.
    #[validate(required.message("This field is required."), max_length(80).message("Must be at most 80 characters."))]
    pub name: String,
    /// Free text.
    #[serde(default)]
    #[validate(max_length(500).message("Must be at most 500 characters."))]
    pub description: Option<String>,
    /// WireGuard listen port.
    #[validate(required.message("This field is required."))]
    pub listen_port: String,
    /// WireGuard persistent keepalive, seconds.
    #[validate(required.message("This field is required."))]
    pub keepalive_s: String,
    /// The hub (a machine's uuid); `None` clears it.
    #[serde(default)]
    pub hub_uuid: Option<uuid::Uuid>,
    /// Days log lines are kept. Missing: unchanged.
    #[serde(default)]
    pub log_retention_days: Option<String>,
}

/// `POST /pools/{pool}/tokens`.
#[derive(Debug, Deserialize, Validate)]
#[validate(authenticated)]
pub struct NewJoinToken {
    /// e.g. "pi-4 one-off".
    #[validate(required.message("This field is required."), max_length(100).message("Must be at most 100 characters."))]
    pub name: String,
    /// How many machines may join with it; 1 is single use.
    #[validate(required.message("This field is required."))]
    pub max_uses: String,
    /// Seconds until it stops working: 15 minutes to 7 days.
    #[validate(between(900, 604_800).message("Must be between 900 and 604800."))]
    pub expires_in_s: u32,
    /// Given to machines that join with it.
    #[serde(default)]
    #[validate(max_items(20).message("Must have at most 20 items."))]
    pub labels: Vec<String>,
}
