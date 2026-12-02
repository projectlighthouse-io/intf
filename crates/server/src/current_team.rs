//! The signed-in user's current team, on Laravel's session, decided by
//! [`identity::teams::guard`]:
//!
//! - [`CurrentTeam`]: a handler input for routes that need a team. Without one, a page visit is
//!   sent (`303`) to `/teams/select` (or `/teams/create` for a user without teams), a `GET`
//!   remembered for [`identity::teams::intended`]; a JSON client gets
//!   `409 {"error":"team_required"}`. A guest gets the guard's answer.
//! - [`RequireCurrentTeam`]: the same as route middleware, for a group of routes; it leaves the
//!   membership on the request, where [`CurrentTeam`] finds it.
//! - [`MaybeTeam`]: the current team if there is one; never turns anyone away.

use identity::teams::{self, Guard, Membership, Visit};
use laravel::{
    auth::Authenticated,
    axum::{
        Json,
        extract::FromRequestParts,
        http::{StatusCode, request::Parts},
        response::{IntoResponse, Response},
    },
    http::{Middleware, Next, Request},
    session::Session,
};

use crate::{guard::AuthUser, web::WebSession};

/// The signed-in user and their current team. See the module docs.
#[derive(Clone, Debug)]
pub struct CurrentTeam {
    /// Who.
    pub user: AuthUser,
    /// Their current team and role in it.
    pub membership: Membership,
}

/// A membership [`RequireCurrentTeam`] already found for this request.
#[derive(Clone)]
struct Found(CurrentTeam);

impl<S: Send + Sync> FromRequestParts<S> for CurrentTeam {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        if let Some(Found(current)) = parts.extensions.get::<Found>() {
            return Ok(current.clone());
        }
        decide(parts, state).await.map_err(|r| *r)
    }
}

/// The signed-in user's current team, or `None`; for pages that work either way.
#[derive(Clone, Debug)]
pub struct MaybeTeam(pub Option<Membership>);

impl<S: Send + Sync> FromRequestParts<S> for MaybeTeam {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        if let Some(Found(current)) = parts.extensions.get::<Found>() {
            return Ok(Self(Some(current.membership.clone())));
        }
        let (user, session, pool) = needs(parts, state).await.map_err(|r| *r)?;
        teams::current(&pool, &WebSession(session), user.id).await.map(Self).map_err(|e| *failed(&e))
    }
}

/// [`CurrentTeam`] as route middleware.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequireCurrentTeam;

impl Middleware for RequireCurrentTeam {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<laravel::http::Response> {
        let (mut parts, body) = request.into_http().into_parts();
        match decide(&mut parts, &()).await {
            Ok(current) => {
                parts.extensions.insert(Found(current));
                Ok(next.run(Request::from_http(laravel::axum::http::Request::from_parts(parts, body))).await)
            }
            Err(response) => Ok(laravel::http::IntoResponse::into_response(*response)),
        }
    }
}

/// A response that turns the request away (boxed: responses are large).
type Rejected = Box<Response>;

/// The signed-in user, the session and the pool; else the guard's answer.
async fn needs<S: Send + Sync>(parts: &mut Parts, state: &S) -> Result<(AuthUser, Session, store::Pool), Rejected> {
    let reject = |e: laravel::Error| Box::new(e.into_response());
    let Authenticated(user) = Authenticated::<AuthUser>::from_request_parts(parts, state).await.map_err(reject)?;
    let session = Session::from_request_parts(parts, state).await.map_err(reject)?;
    let pool = crate::framework::state()
        .await
        .map(|app| app.pool)
        .ok_or_else(|| Box::new((StatusCode::SERVICE_UNAVAILABLE, "starting").into_response()))?;
    Ok((user, session, pool))
}

async fn decide<S: Send + Sync>(parts: &mut Parts, state: &S) -> Result<CurrentTeam, Rejected> {
    let (user, session, pool) = needs(parts, state).await?;
    let path_and_query = parts.uri.path_and_query().map_or("/", |p| p.as_str()).to_owned();
    let visit = Visit {
        get: parts.method == laravel::axum::http::Method::GET,
        path_and_query: &path_and_query,
        json: crate::web::wants_json(&parts.headers),
    };
    match teams::guard(&pool, &WebSession(session), user.id, visit).await.map_err(|e| failed(&e))? {
        Guard::Pass(membership) => Ok(CurrentTeam { user, membership }),
        Guard::TeamRequired => Err(Box::new((StatusCode::CONFLICT, Json(teams::team_required())).into_response())),
        Guard::Redirect(to) => Err(Box::new(crate::web::see_other(to))),
    }
}

fn failed(e: &identity::Error) -> Rejected {
    tracing::error!(error = %e, "teams");
    Box::new(StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
