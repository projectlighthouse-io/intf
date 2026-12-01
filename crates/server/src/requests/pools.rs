//! Pool and join-token forms.

use domain::ids::MachineUuid;
use serde::Deserialize;
use validate::Validate;

/// `POST /pools`.
#[derive(Deserialize, Validate)]
pub struct NewPool {
    /// Display name, e.g. "Sam's home".
    #[validate(required, max = 80)]
    pub name: String,
    /// Free text.
    #[serde(default)]
    #[validate(nullable, max = 500)]
    pub description: Option<String>,
    /// A network to use, e.g. `10.80.1.0/24`. Empty: the next free /24 of the team's range.
    #[serde(default)]
    #[validate(nullable, max = 43)]
    pub mesh_cidr: Option<String>,
}

/// `PATCH /pools/{pool}/settings`. Numbers arrive as text from the form.
#[derive(Deserialize, Validate)]
pub struct PoolSettings {
    /// Display name.
    #[validate(required, max = 80)]
    pub name: String,
    /// Free text.
    #[serde(default)]
    #[validate(nullable, max = 500)]
    pub description: Option<String>,
    /// WireGuard listen port.
    #[validate(required, integer)]
    pub listen_port: String,
    /// WireGuard persistent keepalive, seconds.
    #[validate(required, integer)]
    pub keepalive_s: String,
    /// The hub; `None` clears it.
    #[serde(default)]
    pub hub_uuid: Option<MachineUuid>,
    /// Days log lines are kept. Missing: unchanged.
    #[serde(default)]
    #[validate(nullable, integer)]
    pub log_retention_days: Option<String>,
}

/// `POST /pools/{pool}/tokens`.
#[derive(Deserialize, Validate)]
pub struct NewJoinToken {
    /// e.g. "pi-4 one-off".
    #[validate(required, max = 100)]
    pub name: String,
    /// How many machines may join with it; 1 is single use.
    #[validate(required, integer)]
    pub max_uses: String,
    /// Seconds until it stops working: 15 minutes to 7 days.
    #[validate(between(900, 604_800))]
    pub expires_in_s: u32,
    /// Given to machines that join with it.
    #[serde(default)]
    #[validate(max = 20)]
    pub labels: Vec<String>,
}
