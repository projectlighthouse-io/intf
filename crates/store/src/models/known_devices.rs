//! `known_devices`: the browsers each person has signed in from.

use domain::{ids::UserId, time::Timestamp};
use laravel::model::model;

/// One browser ("Firefox on macOS") a person has signed in from. `(user_id, device)` is unique.
#[model(table = "known_devices")]
pub(crate) struct KnownDevice {
    pub id: i64,
    #[serde(skip)]
    pub user_id: UserId,
    pub device: String,
    pub first_seen_at: Timestamp,
}
