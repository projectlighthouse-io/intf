//! Teams and roles, on the toolkit's `teams` crate. No personal teams: a user creates or
//! joins one, and routes that need a team sit behind `teams::require_current_team`.
//! Organizations exist in the store's types only; phase 1 doesn't use them.

use std::sync::Arc;

use db::Db;
use route::{
    Body, FromRequestParts, IntoResponse,
    http::{Response, StatusCode, request::Parts},
};
use serde::{Deserialize, Serialize};

use crate::{
    handlers::invalid,
    state::{App, Primary},
    users::User,
};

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

/// `{pool}` in a path, resolved by public id. Not a handler input on its own: it says
/// nothing about who may see the pool. Use [`PoolAccess`].
struct PoolParam(domain::pools::Pool);

impl route::Bind<App> for PoolParam {
    const PARAM: &'static str = "pool";
    type Key = domain::ids::PoolUuid;

    async fn resolve(key: Self::Key, app: &App) -> Result<Option<Self>, route::BoxError> {
        use domain::store::PoolStore;
        Ok(app.store.find_pool(key).await?.map(Self))
    }
}

/// The pool `{pool}` names, opened by a member of its team. Anyone else gets 404, the
/// same as for a pool that doesn't exist, so uuids can't be probed.
pub struct PoolAccess {
    /// The pool.
    pub pool: domain::pools::Pool,
    /// The user's role in the pool's team.
    pub role: TeamRole,
    /// Who is asking.
    pub user: User,
}

impl FromRequestParts<App> for PoolAccess {
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Response<Body>> {
        let auth::Authed(user) = auth::Authed::<User>::from_request_parts(parts, app).await?;
        let route::Bound(PoolParam(pool)) = route::Bound::<PoolParam>::from_request_parts(parts, app).await?;
        match teams(&app.db).team_access(pool.team_id.0, user.id).await.map_err(failed)? {
            Some(m) => Ok(Self { pool, role: m.role, user }),
            None => Err(StatusCode::NOT_FOUND.into_response()),
        }
    }
}

/// A [`PoolAccess`] whose role may change the pool: owners and admins. Members get 403.
pub struct ManagePool(pub PoolAccess);

impl std::ops::Deref for ManagePool {
    type Target = PoolAccess;

    fn deref(&self) -> &PoolAccess {
        &self.0
    }
}

impl TeamRole {
    /// Create, change and delete pools; make and revoke join tokens.
    pub fn manages_pools(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Open a terminal on a machine: owners and admins.
    pub fn opens_terminals(self) -> bool {
        self.manages_pools()
    }
}

impl FromRequestParts<App> for ManagePool {
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Response<Body>> {
        let access = PoolAccess::from_request_parts(parts, app).await?;
        if access.role.manages_pools() { Ok(Self(access)) } else { Err(StatusCode::FORBIDDEN.into_response()) }
    }
}

/// Also usable as a handler's last input.
impl route::FromRequest<App> for PoolAccess {
    fn from_request(
        req: route::http::Request<Body>,
        app: &Arc<App>,
    ) -> impl std::future::Future<Output = Result<Self, Response<Body>>> + Send {
        route::from_parts(req, app)
    }
}

/// Also usable as a handler's last input.
impl route::FromRequest<App> for ManagePool {
    fn from_request(
        req: route::http::Request<Body>,
        app: &Arc<App>,
    ) -> impl std::future::Future<Output = Result<Self, Response<Body>>> + Send {
        route::from_parts(req, app)
    }
}

/// `{machine}` in a path, by public id. Like [`PoolParam`], only a step towards
/// [`MachineAccess`].
struct MachineParam(domain::machines::Machine);

impl route::Bind<App> for MachineParam {
    const PARAM: &'static str = "machine";
    type Key = domain::ids::MachineUuid;

    async fn resolve(key: Self::Key, app: &App) -> Result<Option<Self>, route::BoxError> {
        use domain::store::MachineStore;
        Ok(app.store.find_machine(key).await?.map(Self))
    }
}

/// The machine `{machine}` names, in the pool `{pool}` names, opened by a member of the
/// pool's team. A machine of another pool is 404, like one that doesn't exist.
pub struct MachineAccess {
    /// The pool, and who is asking.
    pub pool: PoolAccess,
    /// The machine.
    pub machine: domain::machines::Machine,
}

impl FromRequestParts<App> for MachineAccess {
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Response<Body>> {
        let pool = PoolAccess::from_request_parts(parts, app).await?;
        let route::Bound(MachineParam(machine)) = route::Bound::<MachineParam>::from_request_parts(parts, app).await?;
        if machine.pool_id != pool.pool.id {
            return Err(StatusCode::NOT_FOUND.into_response());
        }
        Ok(Self { pool, machine })
    }
}

/// Also usable as a handler's last input.
impl route::FromRequest<App> for MachineAccess {
    fn from_request(
        req: route::http::Request<Body>,
        app: &Arc<App>,
    ) -> impl std::future::Future<Output = Result<Self, Response<Body>>> + Send {
        route::from_parts(req, app)
    }
}
