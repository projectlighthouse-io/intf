//! `known_devices`: the browsers each person has signed in from.

use domain::{ids::UserId, time::Timestamp};
use laravel::model::model;

/// One browser ("Firefox on macOS") a person has signed in from.
///
/// The table's key is `(user_id, device)`, and a model has one key: `device` stands in for it.
/// Never find, update or delete a `KnownDevice` by key; filter by both columns.
#[model(table = "known_devices")]
pub(crate) struct KnownDevice {
    #[serde(skip)]
    pub user_id: UserId,
    #[key]
    pub device: String,
    pub first_seen_at: Timestamp,
}
