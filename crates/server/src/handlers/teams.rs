//! Creating, picking and switching teams, on [`identity::teams`]. Pages built in floor 6.

use identity::teams::TeamItem;
use laravel::{
    auth::Authenticated,
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use serde::Serialize;

use super::{Result, to};
use crate::{
    access::failed, client_ip::ClientIp, edge::Intf, guard::AuthUser, requests::teams::StoreTeam, web::WebSession,
};

/// Props for `teams/select`.
#[derive(Serialize)]
pub struct SelectPage {
    teams: Vec<TeamItem>,
}

/// `GET /teams/select`: where a page that needs a team sends someone without a pick.
/// No teams yet: create one.
pub async fn select_page(cx: Intf, Authenticated(user): Authenticated<AuthUser>, session: Session) -> Result<Response> {
    let teams = identity::teams::picker(&cx.pool, &WebSession(session), user.id).await.map_err(|e| failed(&e))?;
    if teams.is_empty() {
        return Ok(to(identity::teams::CREATE_PATH).into_response());
    }
    Ok(inertia::render("teams/select", SelectPage { teams }).into_response())
}

/// Props for `teams/create`.
#[derive(Serialize)]
pub struct CreatePage {}

/// `GET /teams/create`.
pub async fn create_page(_: Authenticated<AuthUser>) -> inertia::Page {
    inertia::render("teams/create", CreatePage {})
}

/// `POST /teams`: the creator owns it and it becomes their current team; back to the
/// page that needed a team, if any.
pub async fn store(
    cx: Intf,
    ip: ClientIp,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
    input: Valid<StoreTeam>,
) -> Result<Redirect> {
    let team = identity::teams::create_team(&cx.pool, user.id, input.name.trim()).await.map_err(|e| failed(&e))?;
    crate::activity::record(&cx, team.id, user.id, Some(ip), domain::activity::Activity::TeamCreated).await;
    let web = WebSession(session);
    identity::teams::switch(&cx.pool, &web, user.id, team.uuid).await.map_err(|e| failed(&e))?;
    Ok(to(identity::teams::intended(&web, "/")))
}

/// `POST /teams/{team}/switch`: make it the current team. 404 unless a member.
pub async fn switch(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
    Params(team): Params<uuid::Uuid>,
) -> Result<Redirect> {
    let web = WebSession(session);
    match identity::teams::switch(&cx.pool, &web, user.id, team).await.map_err(|e| failed(&e))? {
        Some(_) => Ok(to(identity::teams::intended(&web, "/"))),
        None => Err(super::not_found()),
    }
}
