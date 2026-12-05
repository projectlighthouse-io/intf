//! `teams`, `team_members` and the `users` columns teams use (`current_team_id`, and the
//! name the store shows). Unlike the other models these are public (`store::TeamRow`, ...):
//! `crates/identity` (team pages, the current team, role checks) runs on them too, and it
//! depends on `store`, not the other way round. the app's (`intf`) own `users` model (sign-in) leaves
//! `current_team_id` to these.

use domain::ids::TeamUuid;
use laravel::{
    db::{self, AnyRow, FromRow},
    model::{Model, model},
};

/// A team. Standalone teams only: `organization_id` stays NULL, so it isn't mapped.
#[model(table = "teams")]
pub struct TeamRow {
    /// Internal id, for queries.
    pub id: i64,
    /// The public id, for URLs and JSON.
    pub uuid: TeamUuid,
    /// e.g. "Sam's lab"; names may repeat.
    pub name: String,
    /// The team's address space (a `Cidr`, checked when read); the database default
    /// (`10.80.0.0/16`) on create.
    #[default]
    pub mesh_range: String,
}

/// `team_members`: a user's place in a team, `role` being `owner`, `admin` or `member` (a key
/// the app doesn't know grants nothing, so it stays text). Its key is `(team_id, user_id)`, so
/// it is a pivot rather than a model (a model has one key, and Laravel uses it to find, save
/// and delete): read and write it through `db::table(TEAM_MEMBERS)`, reading rows as
/// [`TeamMember`].
pub const TEAM_MEMBERS: &str = "team_members";

/// One `team_members` row.
#[derive(Clone, Debug)]
pub struct TeamMember {
    /// `teams.id`.
    pub team_id: i64,
    /// `users.id`.
    pub user_id: i64,
    /// The role's stored key.
    pub role: String,
}

impl FromRow for TeamMember {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(Self { team_id: row.try_get("team_id")?, user_id: row.try_get("user_id")?, role: row.try_get("role")? })
    }
}

/// A user as teams see them: the team they picked last, and what to call them. Only these
/// columns; signing in is the app's (`intf`) `UserRow`.
#[model(table = "users")]
pub struct TeamUserRow {
    /// `users.id`.
    pub id: i64,
    /// The name they gave, if any.
    pub name: Option<String>,
    /// Their email, shown when there's no name.
    pub email: String,
    /// The team the user picked last; unchecked (it may name a team they left).
    pub current_team_id: Option<i64>,
}

/// A team with one member's row: `teams` joined with `team_members` (from [`memberships`]).
#[derive(Clone, Debug)]
pub struct MemberOf(pub TeamRow, pub TeamMember);

impl FromRow for MemberOf {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(Self(TeamRow::from_row(row)?, TeamMember::from_row(row)?))
    }
}

/// `teams` joined with `team_members`, selecting both rows' columns (no column name is in
/// both tables). Filter by `team_members.user_id`; read the rows as [`MemberOf`].
pub fn memberships() -> db::Builder {
    db::table(TeamRow::META.table)
        .join(TEAM_MEMBERS, db::col("team_members.team_id").eq(TeamRow::id))
        .select([db::col("teams.*"), db::col("team_members.*")])
}
