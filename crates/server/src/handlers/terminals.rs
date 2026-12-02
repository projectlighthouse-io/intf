//! Web terminals: a shell on a machine, in the browser. Opening one needs sudo mode; the
//! browser's WebSocket must come from the panel itself (Origin) and belong to the user who
//! opened the session. Only who, when, as whom and why it ended are kept, never contents.

use laravel::{
    auth::{Auth, Authenticated},
    axum::{Json, extract::Query},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use domain::{
    activity::{Activity, Actor, NewActivity},
    ids::{TerminalSessionUuid, UserId},
    mesh::{TerminalEndReason, TerminalSession},
    store::{ActivityStore, MachineStore, TerminalStore},
    time::{Rfc3339, Timestamp},
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::Message;

use super::{invalid, limited, server_error};
use crate::{
    access::MachineAccess,
    bus,
    client_ip::ClientIp,
    rate_limit::{Feature, Subject},
    state::App,
    users::User,
    ws::{WebSocket, WebSocketUpgrade},
};

use super::Result;

fn base(access: &MachineAccess) -> String {
    format!("/pools/{}/machines/{}/terminal", access.pool.pool.uuid, access.machine.uuid)
}

/// `?user=` on the open link.
#[derive(Deserialize)]
pub struct OpenQuery {
    user: Option<String>,
}

/// `GET /pools/{pool}/machines/{machine}/terminal`: start a session (sudo mode), then its
/// page. The shell itself starts when the page's WebSocket attaches. Limited per user by
/// `[rate_limits] terminal_open`.
pub async fn open(
    cx: crate::edge::Intf,
    ip: ClientIp,
    access: MachineAccess,
    user: crate::sudo::RecentlyConfirmed,
    Query(q): Query<OpenQuery>,
) -> Result<Redirect> {
    // A shell on the machine: owners and admins only.
    if !access.pool.role.opens_terminals() {
        return Err(super::forbidden());
    }
    let who = Subject { ip: Some(ip.0), user: Some(user.id), ..Subject::default() };
    cx.limits.hit(Feature::TerminalOpen, &who).await.map_err(|e| limited("terminal", e))?;
    let allowed =
        cx.store.facts(access.machine.id).await.map_err(server_error)?.map(|f| f.terminal_users.0).unwrap_or_default();
    let unix_user = match q.user {
        Some(u) if allowed.contains(&u) => u,
        Some(_) => return Err(invalid("user", "That user isn't allowed on this machine.")),
        None => allowed.first().cloned().ok_or_else(|| {
            invalid("user", "Terminals are off on this machine. Set INTF_TERMINAL_USERS for its agent.")
        })?,
    };
    let session = cx
        .store
        .open_terminal(access.machine.id, UserId(user.id), &unix_user, Timestamp::now())
        .await
        .map_err(server_error)?;
    record(&cx, &access, user.id, Some(ip), Activity::TerminalOpened { session: session.uuid }).await;
    Ok(super::to(format!("{}/{}", base(&access), session.uuid)))
}

/// A session in the switcher.
#[derive(Serialize)]
pub struct SessionItem {
    uuid: TerminalSessionUuid,
    machine_uuid: domain::ids::MachineUuid,
    machine_name: String,
    unix_user: String,
}

/// The session on screen.
#[derive(Serialize)]
pub struct Current {
    #[serde(flatten)]
    item: SessionItem,
    /// `None` once it has ended.
    ws_url: Option<String>,
    started_at: Rfc3339,
    scrollback: String,
}

/// The machine, for the header.
#[derive(Serialize)]
pub struct MachineLink {
    uuid: domain::ids::MachineUuid,
    name: String,
    mesh_ip: String,
}

/// The pool, for the header.
#[derive(Serialize)]
pub struct PoolLink {
    uuid: domain::ids::PoolUuid,
    name: String,
}

/// Props for `machines/terminal`.
#[derive(Serialize)]
pub struct TerminalPage {
    pool: PoolLink,
    machine: MachineLink,
    sessions: Vec<SessionItem>,
    current: Current,
    idle_minutes: u64,
}

/// `{session}` in the path.
#[derive(Deserialize)]
pub struct SessionPath {
    session: TerminalSessionUuid,
}

/// The session `{session}` names, if it is this user's, on this machine.
async fn own_session(cx: &App, access: &MachineAccess, session: TerminalSessionUuid) -> Result<TerminalSession> {
    match cx.store.terminal(session).await.map_err(server_error)? {
        Some(s) if s.machine_id == access.machine.id && s.user_id.0 == access.pool.user.id => Ok(s),
        _ => Err(super::not_found()),
    }
}

/// `GET …/terminal/{session}`.
pub async fn show(
    cx: crate::edge::Intf,
    access: MachineAccess,
    Params(SessionPath { session }): Params<SessionPath>,
) -> Result<inertia::Page> {
    let s = own_session(&cx, &access, session).await?;
    let names = cx.store.machines(access.pool.pool.id).await.map_err(server_error)?;
    let name_of = |id: domain::ids::MachineId| {
        names.iter().find(|m| m.machine.id == id).map(|m| (m.machine.uuid, m.machine.name.to_string()))
    };
    let sessions = cx
        .store
        .open_terminals(UserId(access.pool.user.id))
        .await
        .map_err(server_error)?
        .into_iter()
        .filter_map(|t| {
            name_of(t.machine_id).map(|(uuid, name)| SessionItem {
                uuid: t.uuid,
                machine_uuid: uuid,
                machine_name: name,
                unix_user: t.unix_user,
            })
        })
        .collect();
    let socket = format!("{}/{}/socket", base(&access), s.uuid);
    let ws_url = s.ended_at.is_none().then(|| ws_origin(&cx.cfg.app.url) + &socket);
    let m = &access.machine;
    Ok(inertia::render(
        "machines/terminal",
        TerminalPage {
            pool: PoolLink { uuid: access.pool.pool.uuid, name: access.pool.pool.name.clone() },
            machine: MachineLink { uuid: m.uuid, name: m.name.to_string(), mesh_ip: m.mesh_ip.to_string() },
            sessions,
            current: Current {
                item: SessionItem {
                    uuid: s.uuid,
                    machine_uuid: m.uuid,
                    machine_name: m.name.to_string(),
                    unix_user: s.unix_user,
                },
                ws_url,
                started_at: Rfc3339(s.started_at),
                scrollback: String::new(),
            },
            idle_minutes: cx.cfg.agents.terminal_idle.as_secs() / 60,
        },
    ))
}

/// `https://panel.example` → `wss://panel.example`.
fn ws_origin(app_url: &str) -> String {
    let url = app_url.trim_end_matches('/');
    url.strip_prefix("https://")
        .map_or_else(|| format!("ws://{}", url.trim_start_matches("http://")), |rest| format!("wss://{rest}"))
}

/// `DELETE …/terminal/{session}`: end it.
pub async fn close(
    cx: crate::edge::Intf,
    ip: ClientIp,
    access: MachineAccess,
    Params(SessionPath { session }): Params<SessionPath>,
) -> Result<Redirect> {
    let s = own_session(&cx, &access, session).await?;
    // End it in the store before detaching: the browser's bridge then finds it ended and
    // records nothing, so "closed" is logged once.
    let ended =
        cx.store.close_terminal(s.id, TerminalEndReason::Closed, Timestamp::now()).await.map_err(server_error)?;
    cx.agents.send(access.machine.id, proto::ServerMessage::TerminalClose { session: s.uuid.0 }).await;
    if ended {
        record(
            &cx,
            &access,
            access.pool.user.id,
            Some(ip),
            Activity::TerminalClosed { session: s.uuid, reason: TerminalEndReason::Closed },
        )
        .await;
    }
    Ok(super::to(format!("/pools/{}/machines/{}", access.pool.pool.uuid, access.machine.uuid)))
}

/// Cross-site WebSocket hijacking: browsers attach cookies to a WebSocket opened by any
/// site, so only accept one opened by the panel's own pages.
fn same_origin(origin: Option<&str>, app_url: &str) -> bool {
    origin.is_some_and(|o| o.trim_end_matches('/') == app_url.trim_end_matches('/'))
}

/// What the browser sends.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum FromBrowser {
    Input { data: String },
    Resize { cols: u16, rows: u16 },
}

/// `GET …/terminal/{session}/socket` (WebSocket).
pub async fn socket(
    cx: crate::edge::Intf,
    access: MachineAccess,
    Params(SessionPath { session }): Params<SessionPath>,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    if !same_origin(ws.origin(), &cx.cfg.app.url) {
        return Err(super::forbidden());
    }
    let s = own_session(&cx, &access, session).await?;
    if s.ended_at.is_some() {
        return Err(laravel::abort(410));
    }
    if !cx.agents.is_connected(access.machine.id).await {
        return Err(laravel::abort_with(409, "the machine's agent isn't connected"));
    }
    let app = (*cx).clone();
    Ok(ws.on_upgrade(move |socket| bridge(app, access, s, socket)).into_response())
}

async fn bridge(app: App, access: MachineAccess, s: TerminalSession, mut socket: WebSocket) {
    let machine = access.machine.id;
    // Listen before opening, so no output is missed.
    let mut events = match app.agents.terminal_events(s.uuid.0).await {
        Ok(sub) => sub,
        Err(e) => {
            tracing::error!(error = %e, "listening for terminal output");
            let _ = socket.close(None).await;
            return;
        }
    };
    app.agents
        .send(
            machine,
            proto::ServerMessage::TerminalOpen { session: s.uuid.0, user: s.unix_user.clone(), cols: 80, rows: 24 },
        )
        .await;

    let idle = app.cfg.agents.terminal_idle;
    let mut deadline = tokio::time::Instant::now() + idle;
    let reason = loop {
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => break TerminalEndReason::IdleTimeout,
            event = events.recv() => match event {
                Some(bus::Message::TerminalOutput(bytes)) => if socket.send(Message::binary(bytes)).await.is_err() { break TerminalEndReason::Disconnected },
                Some(bus::Message::TerminalClosed(why)) => {
                    let _ = socket.send(Message::text(format!("\r\n[{why}]\r\n"))).await;
                    break TerminalEndReason::Closed;
                }
                Some(_) => {}
                // Fell too far behind: end it rather than show a terminal with holes.
                None => break TerminalEndReason::Disconnected,
            },
            msg = socket.next() => match msg {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<FromBrowser>(&text) {
                    Ok(FromBrowser::Input { data }) => {
                        deadline = tokio::time::Instant::now() + idle;
                        app.agents.send(machine, proto::ServerMessage::TerminalInput { session: s.uuid.0, data: STANDARD.encode(data.as_bytes()).into() }).await;
                    }
                    Ok(FromBrowser::Resize { cols, rows }) => {
                        app.agents.send(machine, proto::ServerMessage::TerminalResize { session: s.uuid.0, cols: cols.clamp(10, 500), rows: rows.clamp(5, 200) }).await;
                    }
                    Err(_) => {}
                },
                Some(Ok(Message::Close(_)) | Err(_)) | None => break TerminalEndReason::Disconnected,
                Some(Ok(_)) => {}
            },
        }
    };
    if reason != TerminalEndReason::Closed {
        app.agents.send(machine, proto::ServerMessage::TerminalClose { session: s.uuid.0 }).await;
    }
    drop(events);
    let _ = socket.close(None).await;
    match app.store.close_terminal(s.id, reason, Timestamp::now()).await {
        Ok(true) => {
            record(&app, &access, s.user_id.0, None, Activity::TerminalClosed { session: s.uuid, reason }).await;
        }
        // Someone else (Disconnect, the panel shutting down) ended it and logged it.
        Ok(false) => {}
        Err(e) => tracing::error!(error = %e, "closing a terminal"),
    }
}

async fn record(app: &App, access: &MachineAccess, user: i64, ip: Option<ClientIp>, activity: Activity) {
    let event = NewActivity {
        team_id: access.pool.pool.team_id,
        pool_id: Some(access.pool.pool.id),
        machine_id: Some(access.machine.id),
        actor: Actor::User(UserId(user)),
        activity,
        ip: ip.map(|ip| domain::types::IpAddress(ip.0)),
    };
    if let Err(e) = app.store.record(event, Timestamp::now()).await {
        tracing::error!(error = %e, "activity log");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_must_be_the_panel() {
        assert!(!same_origin(None, "https://panel.sam.dev"), "no Origin");
        assert!(!same_origin(Some("https://evil.example"), "https://panel.sam.dev"));
        assert!(!same_origin(Some("https://panel.sam.dev.evil.example"), "https://panel.sam.dev"));
        assert!(same_origin(Some("https://panel.sam.dev"), "https://panel.sam.dev/"));
    }

    #[test]
    fn websocket_urls() {
        assert_eq!(ws_origin("https://panel.sam.dev/"), "wss://panel.sam.dev");
        assert_eq!(ws_origin("http://localhost:3000"), "ws://localhost:3000");
    }
}
