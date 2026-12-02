//! Who may open a pool or machine: members of the pool's team ([`identity::teams`]). No
//! personal teams: a user creates or joins one, and routes that need a team sit behind
//! [`crate::current_team`]. Organizations exist in the store's types only; phase 1 doesn't use
//! them.

use laravel::{
    auth::Authenticated,
    axum::{extract::FromRequestParts, http::request::Parts},
    routing::CurrentRoute,
};

use crate::{guard::AuthUser, users::User};

/// A member's role in a team.
pub use identity::teams::Role as TeamRole;

/// A teams error: logged, a 500.
pub fn failed(e: &identity::Error) -> laravel::Error {
    crate::handlers::server_error(e)
}

/// The value of the route parameter `name`, if the route has one.
pub(crate) fn param(parts: &Parts, name: &str) -> Option<String> {
    parts.extensions.get::<CurrentRoute>()?.params().iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

/// `{name}` in the path, parsed; a value that doesn't parse is a 404, like a row that isn't there.
fn parsed<T: std::str::FromStr>(parts: &Parts, name: &str) -> Result<T, laravel::Error> {
    param(parts, name).and_then(|v| v.parse().ok()).ok_or_else(crate::handlers::not_found)
}

/// The pool `{pool}` names, opened by a member of its team. Anyone else gets 404, the
/// same as for a pool that doesn't exist, so uuids can't be probed. A guest gets the guard's
/// answer.
pub struct PoolAccess {
    /// The pool.
    pub pool: domain::pools::Pool,
    /// The user's role in the pool's team.
    pub role: TeamRole,
    /// Who is asking.
    pub user: User,
}

impl<S: Send + Sync> FromRequestParts<S> for PoolAccess {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, laravel::Error> {
        use domain::store::PoolStore;
        let Authenticated(user) = Authenticated::<AuthUser>::from_request_parts(parts, state).await?;
        let app = crate::framework::state().await.ok_or_else(|| laravel::abort(503))?;
        let uuid: domain::ids::PoolUuid = parsed(parts, "pool")?;
        let pool = app.store.find_pool(uuid).await.map_err(crate::handlers::server_error)?;
        let pool = pool.ok_or_else(crate::handlers::not_found)?;
        match identity::teams::role(&app.pool, pool.team_id.0, user.id).await.map_err(|e| failed(&e))? {
            Some(role) => Ok(Self { pool, role, user: user.user }),
            None => Err(crate::handlers::not_found()),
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

impl<S: Send + Sync> FromRequestParts<S> for ManagePool {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, laravel::Error> {
        let access = PoolAccess::from_request_parts(parts, state).await?;
        if access.role.manages_pools() { Ok(Self(access)) } else { Err(crate::handlers::forbidden()) }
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

impl<S: Send + Sync> FromRequestParts<S> for MachineAccess {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, laravel::Error> {
        use domain::store::MachineStore;
        let pool = PoolAccess::from_request_parts(parts, state).await?;
        let app = crate::framework::state().await.ok_or_else(|| laravel::abort(503))?;
        let uuid: domain::ids::MachineUuid = parsed(parts, "machine")?;
        let machine = app.store.find_machine(uuid).await.map_err(crate::handlers::server_error)?;
        match machine {
            Some(machine) if machine.pool_id == pool.pool.id => Ok(Self { pool, machine }),
            _ => Err(crate::handlers::not_found()),
        }
    }
}
