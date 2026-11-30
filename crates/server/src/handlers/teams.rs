//! Creating, picking and switching teams. Pages built in floor 6.

use auth::Authed;
use route::{Body, Cx, Json, Redirect, http::Response};
use serde::Serialize;
use session::Session;
use teams::{CurrentTeam, Membership, Team, Uuid};
use validate::Valid;

use crate::{
    access::{self, TeamRole, failed},
    client_ip::ClientIp,
    requests::teams::NewTeam,
    state::App,
    users::User,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// A team in the picker.
#[derive(Serialize)]
pub struct TeamItem {
    uuid: Uuid<Team>,
    name: String,
    role: TeamRole,
    current: bool,
}

/// Props for `teams/select`.
#[derive(Serialize)]
pub struct SelectPage {
    teams: Vec<TeamItem>,
}

/// `GET /teams/select`: where `require_current_team` sends someone without a pick.
/// No teams yet: create one.
pub async fn select_page(
    cx: Cx<App>,
    user: Authed<User>,
    current: CurrentTeam<TeamRole>,
) -> Result<std::result::Result<inertia::Page<SelectPage>, Redirect>> {
    let current = current.as_ref().map(|m| m.team.id);
    let teams: Vec<TeamItem> = access::teams(&cx.pool)
        .teams_of(user.id)
        .await
        .map_err(failed)?
        .into_iter()
        .map(|m| TeamItem { current: current == Some(m.team.id), uuid: m.team.uuid, name: m.team.name, role: m.role })
        .collect();
    if teams.is_empty() {
        return Ok(Err(Redirect::to_route("teams.create")));
    }
    Ok(Ok(inertia::render("teams/select", SelectPage { teams })))
}

/// Props for `teams/create`.
#[derive(Serialize)]
pub struct CreatePage {}

/// `GET /teams/create`.
pub async fn create_page(_: Authed<User>) -> inertia::Page<CreatePage> {
    inertia::render("teams/create", CreatePage {})
}

/// `POST /teams`: the creator owns it and it becomes their current team; back to the
/// page that needed a team, if any.
pub async fn store(
    cx: Cx<App>,
    ip: ClientIp,
    user: Authed<User>,
    mut current: CurrentTeam<TeamRole>,
    session: Session,
    input: Valid<Json<NewTeam>>,
) -> Result<Redirect> {
    let t = access::teams(&cx.pool);
    let team = t.create_team(user.id, None, input.name.trim()).await.map_err(failed)?;
    crate::activity::record(&cx, team.id, user.id, Some(ip), domain::activity::Activity::TeamCreated).await;
    if let Some(m) = t.team_access(team.id, user.id).await.map_err(failed)? {
        current.set(&m).await.map_err(failed)?;
    }
    Ok(Redirect::to(teams::intended(&session, "/")))
}

/// `POST /teams/{team}/switch`: make it the current team. 404 unless a member.
pub async fn switch(m: Membership<TeamRole>, mut current: CurrentTeam<TeamRole>, session: Session) -> Result<Redirect> {
    current.set(&m).await.map_err(failed)?;
    Ok(Redirect::to(teams::intended(&session, "/")))
}
