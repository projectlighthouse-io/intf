//! `/agent/connect`: the long-lived connection. The agent proves who it is with its
//! credential, says hello, then beats every few seconds; the server sends configs.

use std::sync::Arc;

use domain::{
    activity::{Activity, Actor},
    machines::{Machine, MachineStatus, PresenceUpdate},
    mesh::DisconnectReason,
    store::{AgentConnectionStore, JoinAttemptStore, MachineStore, PoolStore},
    time::Timestamp,
    types::IpAddress,
};
use futures_util::{SinkExt, StreamExt};
use route::{
    Body, Cx, FromRequestParts, IntoResponse,
    http::{Response, StatusCode, header, request::Parts},
};
use tokio_tungstenite::tungstenite::Message;
use tracing::Instrument;

use crate::{
    client_ip::ClientIp,
    rate_limit::{Feature, Subject},
    secrets,
    state::App,
    ws::{WebSocket, WebSocketUpgrade},
};

/// The machine whose credential is in `Authorization: Bearer`. 401 otherwise.
pub struct AgentMachine(pub Machine);

impl FromRequestParts<App> for AgentMachine {
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Response<Body>> {
        let unauthorized = || StatusCode::UNAUTHORIZED.into_response();
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(unauthorized)?;
        match app.store.machine_by_agent_secret(&secrets::hash(token.trim())).await {
            Ok(Some(m)) => Ok(Self(m)),
            Ok(None) => Err(unauthorized()),
            Err(e) => {
                tracing::error!(error = %e, "agent credential");
                Err(StatusCode::INTERNAL_SERVER_ERROR.into_response())
            }
        }
    }
}

/// `GET /agent/connect` (WebSocket). Limited per machine by `[rate_limits] agent_connect`.
pub async fn connect(
    cx: Cx<App>,
    ip: ClientIp,
    AgentMachine(machine): AgentMachine,
    ws: WebSocketUpgrade,
) -> Response<Body> {
    let who = Subject { ip: Some(ip.0), machine: Some(machine.id.0), ..Subject::default() };
    if let Err(e) = cx.limits.hit(Feature::AgentConnect, &who).await {
        return e.into_response();
    }
    let app = (*cx).clone();
    let span = tracing::info_span!("agent", machine = %machine.uuid, name = %machine.name);
    ws.on_upgrade(move |socket| run(app, ip, machine, socket).instrument(span))
}

async fn run(app: App, ip: ClientIp, machine: Machine, mut socket: WebSocket) {
    let now = Timestamp::now();
    let conn = match app.store.open_connection(machine.id, None, Some(IpAddress(ip.0)), now).await {
        Ok(id) => id,
        Err(e) => return tracing::error!(error = %e, "recording the connection"),
    };
    let (generation, mut outbox) = app.agents.register(machine.id);
    tracing::info!("agent connected");

    let first = super::join::config(&app, machine.pool_id, &machine).await;
    let mut reason = DisconnectReason::NetworkLost;
    if send(&mut socket, &proto::ServerMessage::Config(first)).await.is_ok() {
        loop {
            tokio::select! {
                incoming = socket.next() => match incoming {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<proto::AgentMessage>(&text) {
                        Ok(msg) => handle(&app, ip, &machine, msg).await,
                        Err(e) => tracing::warn!(error = %e, "unreadable agent message"),
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                outgoing = outbox.recv() => match outgoing {
                    Some(msg) => {
                        let bye = matches!(msg, proto::ServerMessage::Goodbye { .. });
                        if send(&mut socket, &msg).await.is_err() || bye {
                            if bye { reason = DisconnectReason::Removed; }
                            break;
                        }
                    }
                    // Replaced by a newer connection from the same machine.
                    None => {
                        reason = DisconnectReason::Replaced;
                        break;
                    }
                },
            }
        }
    }
    let _ = socket.close(None).await;
    app.agents.unregister(machine.id, generation);
    if let Err(e) = app.store.close_connection(conn, reason, Timestamp::now()).await {
        tracing::error!(error = %e, "recording the disconnect");
    }
    tracing::info!(?reason, "agent disconnected");
}

async fn send(socket: &mut WebSocket, msg: &proto::ServerMessage) -> Result<(), ()> {
    let json = serde_json::to_string(msg).map_err(drop)?;
    socket.send(Message::text(json)).await.map_err(drop)
}

async fn handle(app: &App, ip: ClientIp, machine: &Machine, msg: proto::AgentMessage) {
    let now = Timestamp::now();
    match msg {
        proto::AgentMessage::PingResult { .. }
        | proto::AgentMessage::TerminalOutput { .. }
        | proto::AgentMessage::TerminalClosed { .. } => {}
        proto::AgentMessage::Hello { facts, agent_version, .. } => {
            let facts = super::join::from_proto(machine, &facts, &agent_version, now);
            if let Err(e) = app.store.save_facts(facts).await {
                tracing::error!(error = %e, "saving facts");
            }
        }
        proto::AgentMessage::Heartbeat { peers, addresses, .. } => {
            heartbeat(app, ip, machine, &peers, &addresses, now).await;
        }
    }
}

/// Presence (one narrow write), and the status changes a heartbeat implies.
async fn heartbeat(
    app: &App,
    ip: ClientIp,
    machine: &Machine,
    peers: &[proto::PeerStatus],
    addresses: &[std::net::IpAddr],
    now: Timestamp,
) {
    let result = async {
        let Some(pool) = app.store.pool_by_id(machine.pool_id).await? else { return Ok(()) };
        let current = app.store.machine(pool.id, machine.uuid).await?;
        let before =
            app.store.machines(pool.id).await?.into_iter().find(|m| m.machine.id == machine.id).map(|m| m.presence);

        let public_ip = addresses.contains(&ip.0).then_some(IpAddress(ip.0));
        let last_handshake_at = peers.iter().filter_map(|p| p.last_handshake).max().map(Timestamp);
        let update =
            PresenceUpdate { wg_endpoint: None, public_ip, behind_nat: public_ip.is_none(), last_handshake_at };
        app.store.record_presence(machine.id, update, now).await?;

        let is_hub = pool.hub_machine_id == Some(machine.id);
        // The others reach the hub at its public address: tell them when it moves.
        if is_hub && before.is_some_and(|p| p.public_ip != public_ip) {
            super::push_pool(app, pool.id).await;
        }

        // A spoke is on the mesh once it has shaken hands with the hub, recently.
        let fresh = last_handshake_at.is_some_and(|t| t.0 >= now.minus(app.cfg.agents.offline_after).0);
        if current.status == MachineStatus::Online || !(is_hub || fresh) {
            return Ok(());
        }
        // Finish the join first, so nobody sees an online machine with a join still going.
        let activity = if current.status == MachineStatus::Joining {
            match finish_join(app, machine, now).await? {
                Some(token) => Activity::MachineJoined { token },
                None => Activity::MachineOnline,
            }
        } else {
            Activity::MachineOnline
        };
        app.store.set_status(machine.id, MachineStatus::Online, now).await?;
        crate::activity::machine(app, &pool, machine.id, Actor::Agent(machine.id), activity).await;
        Ok::<_, domain::store::StoreError>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, "heartbeat");
    }
}

/// The join's last step is done (a hub's already was). Returns the token it used, for the
/// "joined" event: a machine has joined when it first comes online.
async fn finish_join(
    app: &App,
    machine: &Machine,
    now: Timestamp,
) -> Result<Option<domain::ids::JoinTokenUuid>, domain::store::StoreError> {
    let Some(attempt) = app.store.latest_attempt(machine.id).await? else { return Ok(None) };
    let mut steps = attempt.steps.0.clone();
    if let Some(last) = steps.last_mut()
        && last.status != domain::join::StepStatus::Done
    {
        last.status = domain::join::StepStatus::Done;
        last.finished_at = Some(now);
        app.store.update_attempt(attempt.id, None, &steps, None).await?;
    }
    let token = sqlx::query_scalar("select t.uuid from join_tokens t where t.id = ?")
        .bind(attempt.join_token_id)
        .fetch_optional(app.db.pool())
        .await
        .map_err(|e| domain::store::StoreError::Db(Box::new(e)))?;
    Ok(token)
}
