//! Teams, on the tables the toolkit's `teams` crate wrote (`teams`, `team_members`,
//! `users.current_team_id`): only what intf uses. No organizations, invitations or member
//! management; standalone teams only (`organization_id` stays NULL, so names may repeat).
//!
//! The current team is the one the user picked: cached in the session under
//! [`CURRENT_TEAM`] and stored in `users.current_team_id`, so a new login lands on it.
//! There is no fallback to another team: one the user lost access to is cleared from both.
//!
//! Internal ids (`i64`) are for queries only; what serializes carries uuids.
//!
//! The rows are `store`'s models (`store::TeamRow`, `TeamUserRow`, and the `TEAM_MEMBERS` pivot), which
//! `store` reads too; calls need a Laravel context (see the crate docs). A role is read fresh
//! on every check (one query, by team and user together), and a team is created with its
//! owner in one transaction, so no team exists without one.

use domain::ids::TeamUuid;
use laravel::db;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use store::{MemberOf, TEAM_MEMBERS, TeamMember, TeamRow, TeamUserRow, memberships};

use crate::{Error, SessionData};

/// Session key: the current team's id, a cache of `users.current_team_id`.
pub const CURRENT_TEAM: &str = "current_team";
/// Session key: the page [`guard`] turned away, for [`intended`] after a pick.
pub const INTENDED: &str = "_teams_intended";
/// Where [`guard`] sends a user who has teams but no current one.
pub const SELECT_PATH: &str = "/teams/select";
/// Where [`guard`] sends a user without any team.
pub const CREATE_PATH: &str = "/teams/create";

/// A member's role in a team. Serializes as its stored key.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything; the role a team's creator gets.
    Owner,
    /// Manages members and settings.
    Admin,
    /// Uses the team's pools.
    Member,
}

impl Role {
    /// The value stored in `team_members.role`. Changing one needs a migration.
    pub fn key(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }

    /// The role for a stored key; `None` for one intf doesn't define (it grants nothing).
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "member" => Some(Self::Member),
            _ => None,
        }
    }

    /// Create, change and delete pools; make and revoke join tokens: owners and admins.
    pub fn manages_pools(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Open a terminal on a machine: owners and admins.
    pub fn opens_terminals(self) -> bool {
        self.manages_pools()
    }
}

/// A team. Serializes as `{ "uuid", "name" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Team {
    /// Internal id, for queries.
    #[serde(skip)]
    pub id: i64,
    /// The public id, for URLs and JSON.
    pub uuid: Uuid,
    /// e.g. "Sam's lab".
    pub name: String,
}

/// A user's place in a team. Serializes as `{ "team": { "uuid", "name" }, "role" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Membership {
    /// The team.
    pub team: Team,
    /// The user's role in it.
    pub role: Role,
}

/// A member and their role. Not `Serialize`: `user_id` is internal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    /// `users.id`.
    pub user_id: i64,
    /// Their role.
    pub role: Role,
}

/// A team in the picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TeamItem {
    /// The team's public id.
    pub uuid: Uuid,
    /// Its name.
    pub name: String,
    /// The user's role.
    pub role: Role,
    /// Whether it is the current team.
    pub current: bool,
}

impl From<TeamRow> for Team {
    fn from(row: TeamRow) -> Self {
        Self { id: row.id, uuid: row.uuid.0, name: row.name }
    }
}

/// A membership from a joined row; `None` for a role intf doesn't define (it grants nothing).
fn membership_of(MemberOf(team, member): MemberOf) -> Option<Membership> {
    Some(Membership { role: Role::from_key(&member.role)?, team: team.into() })
}

/// A new team owned by `owner`, standing alone (names may repeat). The team and its owner's
/// membership are written in one transaction: there is never a team without its owner.
///
/// # Errors
/// The database.
pub async fn create_team(owner: i64, name: &str) -> Result<Team, Error> {
    let name = name.to_owned();
    let row = db::transaction(async move |_| {
        let team = TeamRow::create().uuid(TeamUuid(Uuid::now_v7())).name(name).await?;
        db::table(TEAM_MEMBERS)
            .insert(db::values! { team_id: team.id, user_id: owner, role: Role::Owner.key() })
            .await?;
        Ok(team)
    })
    .await?;
    Ok(row.into())
}

/// The team with this public id.
///
/// # Errors
/// The database.
pub async fn team_by_uuid(uuid: Uuid) -> Result<Option<Team>, Error> {
    Ok(TeamRow::query().filter(TeamRow::uuid.eq(TeamUuid(uuid))).first().await?.map(Into::into))
}

/// `user`'s role in `team`; `None` if not a member.
///
/// # Errors
/// The database.
pub async fn role(team: i64, user: i64) -> Result<Option<Role>, Error> {
    let member = db::table(TEAM_MEMBERS)
        .filter(db::col("team_id").eq(team) & db::col("user_id").eq(user))
        .first::<TeamMember>()
        .await?;
    Ok(member.and_then(|m| Role::from_key(&m.role)))
}

/// `user`'s membership of the team with internal id `team`; `None` if not a member (or no
/// such team).
///
/// # Errors
/// The database.
pub async fn membership(team: i64, user: i64) -> Result<Option<Membership>, Error> {
    let row = memberships()
        .filter(TeamRow::id.eq(team) & db::col("team_members.user_id").eq(user))
        .first::<MemberOf>()
        .await?;
    Ok(row.and_then(membership_of))
}

/// [`membership`] for the team with this public id: what a `{team}` path parameter opens.
///
/// # Errors
/// The database.
pub async fn membership_by_uuid(team: Uuid, user: i64) -> Result<Option<Membership>, Error> {
    let row = memberships()
        .filter(TeamRow::uuid.eq(TeamUuid(team)) & db::col("team_members.user_id").eq(user))
        .first::<MemberOf>()
        .await?;
    Ok(row.and_then(membership_of))
}

/// Every team `user` belongs to, by team id.
///
/// # Errors
/// The database.
pub async fn teams_of(user: i64) -> Result<Vec<Membership>, Error> {
    let rows =
        memberships().filter(db::col("team_members.user_id").eq(user)).order_by(TeamRow::id).get::<MemberOf>().await?;
    Ok(rows.into_iter().filter_map(membership_of).collect())
}

/// A team's members, by user id.
///
/// # Errors
/// The database.
pub async fn team_members(team: i64) -> Result<Vec<Member>, Error> {
    let rows: Vec<TeamMember> =
        db::table(TEAM_MEMBERS).filter(db::col("team_id").eq(team)).order_by(db::col("user_id")).get().await?;
    Ok(rows.into_iter().filter_map(|m| Some(Member { user_id: m.user_id, role: Role::from_key(&m.role)? })).collect())
}

/// The team `user` picked last (`users.current_team_id`), unchecked: it may be stale.
///
/// # Errors
/// The database.
pub async fn current_team_id(user: i64) -> Result<Option<i64>, Error> {
    let row = TeamUserRow::query().filter(TeamUserRow::id.eq(user)).first().await?;
    Ok(row.and_then(|u| u.current_team_id))
}

/// Store `user`'s pick; `None` clears it.
///
/// # Errors
/// The database.
pub async fn set_current_team_id(user: i64, team: Option<i64>) -> Result<(), Error> {
    TeamUserRow::query().filter(TeamUserRow::id.eq(user)).update().current_team_id(team).await?;
    Ok(())
}

/// The team `user` picked: the session's cached id, else the stored one. A pick the user can
/// no longer open (team deleted, or they were removed) is cleared from the session and the
/// database, and this is `None`; it never falls back to another team.
///
/// # Errors
/// The database.
pub async fn current(session: &dyn SessionData, user: i64) -> Result<Option<Membership>, Error> {
    let cached = session.get(CURRENT_TEAM).as_ref().and_then(Value::as_i64);
    let saved = current_team_id(user).await?;
    let mut found = None;
    for id in [cached, saved].into_iter().flatten() {
        found = membership(id, user).await?;
        if found.is_some() {
            break;
        }
    }
    match &found {
        Some(m) if cached != Some(m.team.id) => session.put(CURRENT_TEAM, m.team.id.into()),
        Some(_) => {}
        None => {
            if cached.is_some() {
                session.take(CURRENT_TEAM);
            }
            if saved.is_some() {
                set_current_team_id(user, None).await?;
            }
        }
    }
    Ok(found)
}

/// Make `membership`'s team `user`'s current team, in the session and the database. Takes a
/// [`Membership`], so only a team the user belongs to.
///
/// # Errors
/// The database.
pub async fn set_current(session: &dyn SessionData, user: i64, membership: &Membership) -> Result<(), Error> {
    set_current_team_id(user, Some(membership.team.id)).await?;
    session.put(CURRENT_TEAM, membership.team.id.into());
    Ok(())
}

/// Forget `user`'s pick, in the session and the database.
///
/// # Errors
/// The database.
pub async fn clear_current(session: &dyn SessionData, user: i64) -> Result<(), Error> {
    set_current_team_id(user, None).await?;
    session.take(CURRENT_TEAM);
    Ok(())
}

/// `POST /teams/{team}/switch`: make the team with this uuid current. `None` (a 404) unless
/// `user` is a member; then nothing changes.
///
/// # Errors
/// The database.
pub async fn switch(session: &dyn SessionData, user: i64, team: Uuid) -> Result<Option<Membership>, Error> {
    let Some(m) = membership_by_uuid(team, user).await? else { return Ok(None) };
    set_current(session, user, &m).await?;
    Ok(Some(m))
}

/// The team picker: `user`'s teams with their role, the current one flagged.
///
/// # Errors
/// The database.
pub async fn picker(session: &dyn SessionData, user: i64) -> Result<Vec<TeamItem>, Error> {
    let current = current(session, user).await?.map(|m| m.team.id);
    Ok(teams_of(user)
        .await?
        .into_iter()
        .map(|m| TeamItem { current: current == Some(m.team.id), uuid: m.team.uuid, name: m.team.name, role: m.role })
        .collect())
}

/// Remember the page a user was sent away from (path and query), for [`intended`].
pub fn remember_intended(session: &dyn SessionData, path_and_query: &str) {
    session.put(INTENDED, path_and_query.into());
}

/// Where [`guard`] turned the user away from, or `default`. Taken: once only.
pub fn intended(session: &dyn SessionData, default: &str) -> String {
    session.take(INTENDED).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_else(|| default.to_owned())
}

/// The request [`guard`] looks at.
#[derive(Clone, Copy, Debug)]
pub struct Visit<'a> {
    /// A `GET`: only those are remembered for [`intended`].
    pub get: bool,
    /// The path and query, e.g. `/pools/create?from=x`.
    pub path_and_query: &'a str,
    /// A JSON client ([`wants_json`]): gets a 409 instead of a redirect.
    pub json: bool,
}

/// What [`guard`] decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Guard {
    /// The user has a current team: go on, with it.
    Pass(Membership),
    /// A JSON client without a current team: `409 {"error":"team_required"}`
    /// ([`team_required`]).
    TeamRequired,
    /// A page visit without a current team: redirect here ([`SELECT_PATH`] if the user has
    /// teams, else [`CREATE_PATH`]).
    Redirect(&'static str),
}

/// Only requests with a current team pass. Without one, JSON clients get [`Guard::TeamRequired`]
/// and pages a redirect to the picker (or to "create a team" for a user without any team);
/// a `GET` is remembered for [`intended`].
///
/// # Errors
/// The database.
pub async fn guard(session: &dyn SessionData, user: i64, visit: Visit<'_>) -> Result<Guard, Error> {
    if let Some(m) = current(session, user).await? {
        return Ok(Guard::Pass(m));
    }
    if visit.json {
        return Ok(Guard::TeamRequired);
    }
    if visit.get {
        remember_intended(session, visit.path_and_query);
    }
    let has_team = !teams_of(user).await?.is_empty();
    Ok(Guard::Redirect(if has_team { SELECT_PATH } else { CREATE_PATH }))
}

/// The body of [`Guard::TeamRequired`]'s 409: `{"error":"team_required"}`.
pub fn team_required() -> Value {
    serde_json::json!({ "error": "team_required" })
}

/// Whether a request wants JSON: it accepts `application/json` and isn't an Inertia visit
/// (those get the redirect, like pages).
pub fn wants_json(accept: Option<&str>, inertia: bool) -> bool {
    !inertia && accept.is_some_and(|a| a.contains("application/json"))
}
