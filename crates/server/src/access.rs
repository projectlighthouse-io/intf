//! Teams and roles, on the toolkit's `teams` crate. No personal teams: a user creates or
//! joins one, and routes that need a team sit behind `teams::require_current_team`.
//! Organizations exist in the store's types only; phase 1 doesn't use them.

use db::Db;
use route::{
    Body, IntoResponse,
    http::{Response, StatusCode},
};
use serde::{Deserialize, Serialize};

use crate::{handlers::invalid, state::Primary};

/// The teams store on SQLite.
pub type Store = teams::SqliteStore<TeamRole, OrgRole>;

/// The teams service.
pub type Teams = teams::Teams<Store>;

/// Teams on the app's database.
pub fn teams(db: &Db<Primary>) -> Teams {
    teams::Teams::new(teams::SqliteStore::new(db.pool().clone()))
}

/// A member's role in a team.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    /// Everything, including deleting the team.
    Owner,
    /// Manages members and settings.
    Admin,
    /// Uses the team's pools.
    Member,
}

/// A role in an organization. Unused in phase 1; the store's type needs one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    /// Owns the organization.
    Owner,
    /// Manages it.
    Admin,
    /// Belongs to it.
    Member,
}

/// Map each role to the key stored in the database. Renaming a variant is fine;
/// changing a key needs a migration.
macro_rules! keys {
    ($role:ty { $($variant:ident = $key:literal),* $(,)? }) => {
        impl teams::Role for $role {
            const OWNER: Self = Self::Owner;
            fn key(&self) -> &'static str {
                match self { $(Self::$variant => $key),* }
            }
            fn from_key(key: &str) -> Option<Self> {
                match key { $($key => Some(Self::$variant),)* _ => None }
            }
        }
    };
}

keys!(TeamRole { Owner = "owner", Admin = "admin", Member = "member" });
keys!(OrgRole { Owner = "owner", Admin = "admin", Member = "member" });

impl teams::OrgRole for OrgRole {
    fn manages_teams(&self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

/// A teams error as a response: a 422 under the right field, a 404, or a logged 500.
pub fn failed(e: teams::Error) -> Response<Body> {
    match e {
        teams::Error::NameTaken => invalid("name", "Another team has that name."),
        teams::Error::LastOwner => invalid("role", "Make someone else an owner first."),
        teams::Error::NotMember | teams::Error::NotFound => StatusCode::NOT_FOUND.into_response(),
        other => {
            tracing::error!(error = %other, "teams");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
