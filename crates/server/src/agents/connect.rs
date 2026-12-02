//! `/agent/connect`: the long-lived connection. The agent proves who it is with its
//! credential, says hello, then beats every few seconds; the server sends configs.

use base64::{Engine, engine::general_purpose::STANDARD};
use domain::{
    activity::{Activity, Actor},
    alerts::AlertKind,
    machines::{Machine, MachineStatus, PresenceUpdate},
    mesh::DisconnectReason,
    store::{AgentConnectionStore, JoinAttemptStore, MachineStore, MeshLinkStore, MetricsStore, PingStore, PoolStore},
    time::Timestamp,
    types::IpAddress,
};
use futures_util::{SinkExt, StreamExt};
use route::{
    IntoResponse,
    http::{StatusCode, header, request::Parts},
};
use tokio_tungstenite::tungstenite::Message;
use tracing::Instrument;

use crate::{
    bus,
    client_ip::ClientIp,
    edge::Intf,
    rate_limit::{Feature, Subject},
    secrets,
    state::App,
    ws::{WebSocket, WebSocketUpgrade},
};

/// The machine whose credential is in `Authorization: Bearer`. 401 otherwise.
pub struct AgentMachine(pub Machine);

impl laravel::axum::extract::FromRequestParts<()> for AgentMachine {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, (): &()) -> Result<Self, Self::Rejection> {
        let app = crate::framework::state().await.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        match app.store.machine_by_agent_secret(&secrets::hash(token.trim())).await {
            Ok(Some(m)) => Ok(Self(m)),
            Ok(None) => Err(StatusCode::UNAUTHORIZED),
            Err(e) => {
                tracing::error!(error = %e, "agent credential");
                Err(StatusCode::INTERNAL_SERVER_ERROR)
            }
        }
    }
}

/// `GET /agent/connect` (WebSocket). Limited per machine by `[rate_limits] agent_connect`.
pub async fn connect(
    Intf(app): Intf,
    ip: ClientIp,
    AgentMachine(machine): AgentMachine,
    ws: WebSocketUpgrade,
) -> laravel::axum::response::Response {
    let who = Subject { ip: Some(ip.0), machine: Some(machine.id.0), ..Subject::default() };
    if let Err(e) = app.limits.hit(Feature::AgentConnect, &who).await {
        return crate::edge::axum_response(e.into_response());
    }
    let span = tracing::info_span!("agent", machine = %machine.uuid, name = %machine.name);
    crate::edge::axum_response(ws.on_upgrade(move |socket| run(app, ip, machine, socket).instrument(span)))
}

async fn run(app: App, ip: ClientIp, machine: Machine, mut socket: WebSocket) {
    let now = Timestamp::now();
    let conn = match app.store.open_connection(machine.id, None, Some(IpAddress(ip.0)), now).await {
        Ok(id) => id,
        Err(e) => return tracing::error!(error = %e, "recording the connection"),
    };
    let mut inbox = match app.agents.listen(machine.id, conn).await {
        Ok(sub) => sub,
        Err(e) => {
            tracing::error!(error = %e, "listening for the agent's messages");
            if let Err(e) = app.store.close_connection(conn, DisconnectReason::ServerRestart, Timestamp::now()).await {
                tracing::error!(error = %e, "recording the disconnect");
            }
            return;
        }
    };
    tracing::info!("agent connected");

    let first = super::join::config(&app, machine.pool_id, &machine).await;
    let mut reason = DisconnectReason::NetworkLost;
    let mut draining = app.draining.subscribe();
    let drained = async move {
        // The guard wait_for returns isn't Send: drop it right here.
        let _ = draining.wait_for(|d| *d).await.map(drop);
    };
    tokio::pin!(drained);
    let sources = super::logs::sources_message(&app, &machine).await;
    let mut budget = super::logs::Budget::new(app.cfg.agents.log_lines_per_minute);
    if send(&mut socket, &proto::ServerMessage::Config(first)).await.is_ok()
        && send(&mut socket, &sources).await.is_ok()
    {
        loop {
            tokio::select! {
                // This instance is stopping: close, and the agent reconnects to the next one.
                () = &mut drained => {
                    reason = DisconnectReason::ServerRestart;
                    break;
                }
                incoming = socket.next() => match incoming {
                    Some(Ok(Message::Text(text))) => match super::parse::<proto::AgentMessage>(&text) {
                        Ok(msg) => handle(&app, ip, &machine, msg, &mut budget).await,
                        Err(e) => tracing::warn!(error = %e, "unreadable agent message"),
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                outgoing = inbox.recv() => match outgoing {
                    Some(bus::Message::ToAgent(msg)) => {
                        let bye = matches!(msg, proto::ServerMessage::Goodbye { .. });
                        if send(&mut socket, &msg).await.is_err() || bye {
                            if bye { reason = DisconnectReason::Removed; }
                            break;
                        }
                    }
                    // A newer connection from the same machine took over.
                    Some(bus::Message::Replaced { connection }) if connection != conn.0 => {
                        reason = DisconnectReason::Replaced;
                        break;
                    }
                    Some(_) => {}
                    // Fell too far behind (or the bus went away): the agent reconnects
                    // and gets everything again.
                    None => {
                        tracing::warn!("agent too slow; dropping its connection");
                        break;
                    }
                },
            }
        }
    }
    let _ = socket.close(None).await;
    drop(inbox);
    if let Err(e) = app.store.close_connection(conn, reason, Timestamp::now()).await {
        tracing::error!(error = %e, "recording the disconnect");
    }
    tracing::info!(?reason, "agent disconnected");
}

async fn send(socket: &mut WebSocket, msg: &proto::ServerMessage) -> Result<(), ()> {
    let json = serde_json::to_string(msg).map_err(drop)?;
    socket.send(Message::text(json)).await.map_err(drop)
}

async fn handle(
    app: &App,
    ip: ClientIp,
    machine: &Machine,
    msg: proto::AgentMessage,
    budget: &mut super::logs::Budget,
) {
    let now = Timestamp::now();
    tracing::debug!(kind = msg.kind(), "agent message");
    match msg {
        proto::AgentMessage::UpdateFailed { version, error } => {
            tracing::warn!(%version, %error, "agent refused an update");
            crate::releases::refused(app, machine, &version, &error).await;
        }
        proto::AgentMessage::Logs { batches } => super::logs::ingest(app, machine, batches, budget).await,
        proto::AgentMessage::PingResult { id, replies } => ping_result(app, machine, id, &replies).await,
        proto::AgentMessage::TerminalOutput { session, data } => match STANDARD.decode(data.0) {
            Ok(bytes) => app.agents.terminal_event(session, bus::Message::TerminalOutput(bytes)).await,
            Err(_) => tracing::warn!(%session, "terminal output isn't base64"),
        },
        proto::AgentMessage::TerminalClosed { session, reason } => {
            app.agents.terminal_event(session, bus::Message::TerminalClosed(reason)).await;
        }
        proto::AgentMessage::Hello { facts, agent_version, terminal_users, .. } => {
            let mut facts = super::join::from_proto(machine, &facts, &agent_version, now);
            facts.terminal_users = sqlx::types::Json(terminal_users);
            if let Err(e) = app.store.save_facts(facts).await {
                tracing::error!(error = %e, "saving facts");
            }
        }
        proto::AgentMessage::Heartbeat { peers, addresses, metrics, firewall } => {
            heartbeat(app, ip, machine, &peers, &addresses, now).await;
            if let Some(m) = metrics {
                record_metrics(app, machine, &m, now).await;
            }
            if let Some(f) = firewall {
                record_firewall(app, machine, f, now).await;
            }
        }
    }
}

/// A ping came back: `id` is its run. Finish the run if this machine sent it and it's
/// still going (not timed out); a link's latency is the mean round trip.
async fn ping_result(app: &App, machine: &Machine, id: u64, replies: &[Option<f64>]) {
    let Ok(run) = i64::try_from(id).map(domain::ids::PingRunId) else { return };
    let run = match app.store.finish_ping(run, Some(machine.id), replies).await {
        Ok(Some(run)) => run,
        Ok(None) => return tracing::debug!(run = run.0, "ping answered late, or not ours"),
        Err(e) => return tracing::error!(error = %e, "finishing a ping"),
    };
    let got: Vec<f64> = replies.iter().flatten().copied().collect();
    if let (Some(pair), false) = (domain::mesh::MachinePair::new(machine.id, run.to_machine_id), got.is_empty()) {
        #[allow(clippy::cast_precision_loss)] // at most 10 packets
        let mean = got.iter().sum::<f64>() / got.len() as f64;
        if let Err(e) = app.store.set_latency(pair, domain::types::Millis(mean)).await {
            tracing::error!(error = %e, "link latency");
        }
    }
}

/// What the agent's firewall is doing. Versions are 63-bit (see `mesh::firewall_for`); 0
/// means "no rules in force" (allow-all).
async fn record_firewall(app: &App, machine: &Machine, f: proto::FirewallStatus, now: Timestamp) {
    if let Some(e) = &f.error {
        tracing::warn!(error = %e, "agent's firewall failed closed");
    }
    let state = domain::access::FirewallState {
        machine_id: machine.id,
        rules_version: f.applied.and_then(|v| i64::try_from(v).ok()).unwrap_or(0),
        applied_at: f.applied.map(|_| now),
        error: f.error.map(|e| e.chars().take(500).collect()),
        dropped_packets: i64::try_from(f.dropped).unwrap_or(i64::MAX),
        updated_at: now,
    };
    if let Err(e) = domain::store::AccessStore::save_firewall_state(&app.store, state).await {
        tracing::error!(error = %e, "recording the firewall");
    }
}

/// One health sample per heartbeat (at most one per second).
async fn record_metrics(app: &App, machine: &Machine, m: &proto::Metrics, now: Timestamp) {
    let bytes = |b: Option<u64>| b.and_then(|b| i64::try_from(b).ok()).map(domain::types::Bytes);
    let sample = domain::mesh::MachineMetric {
        machine_id: machine.id,
        recorded_at: now,
        cpu_pct: m.cpu_pct.map(|c| c.clamp(0.0, 100.0)),
        load_1m: m.load_1m.filter(|l| *l >= 0.0),
        mem_used_bytes: bytes(m.mem_used_bytes),
        disk_used_bytes: bytes(m.disk_used_bytes),
        temp_c: m.temp_c,
        swap_used_bytes: bytes(m.swap_used_bytes),
        net_rx_bytes: bytes(m.net_rx_bytes),
        net_tx_bytes: bytes(m.net_tx_bytes),
    };
    if let Err(e) = app.store.record_metric(sample).await {
        tracing::error!(error = %e, "recording metrics");
    }
}

/// The hub's view of each spoke becomes that link's state.
async fn record_links(
    app: &App,
    pool: &domain::pools::Pool,
    hub: &Machine,
    peers: &[proto::PeerStatus],
    now: Timestamp,
) -> Result<(), domain::store::StoreError> {
    let machines = app.store.machines(pool.id).await?;
    for p in peers {
        let Some(spoke) = machines.iter().find(|m| m.machine.wg_public_key.to_string() == p.public_key) else {
            continue;
        };
        let Some(pair) = domain::mesh::MachinePair::new(hub.id, spoke.machine.id) else { continue };
        let bytes = |b: u64| domain::types::Bytes(i64::try_from(b).unwrap_or(i64::MAX));
        app.store
            .upsert_link(
                pool.id,
                pair,
                domain::mesh::LinkPath::Direct,
                p.last_handshake.map(Timestamp),
                bytes(p.rx_bytes),
                bytes(p.tx_bytes),
                now,
            )
            .await?;
    }
    Ok(())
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
        if is_hub {
            record_links(app, &pool, machine, peers, now).await?;
        }
        // The others reach the hub at its public address: tell them when it moves.
        if is_hub && before.as_ref().is_some_and(|p| p.public_ip != public_ip) {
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
                None => Activity::MachineOnline { offline_since: None },
            }
        } else {
            Activity::MachineOnline { offline_since: before.and_then(|p| p.offline_since) }
        };
        app.store.set_status(machine.id, MachineStatus::Online, now).await?;
        let joined = matches!(activity, Activity::MachineJoined { .. });
        let event = crate::activity::machine(app, &pool, machine.id, Actor::Agent(machine.id), activity).await;
        if joined {
            let title = format!("{} joined {}", machine.name, pool.name);
            let body = format!("Mesh IP {}.", machine.mesh_ip);
            crate::alerts::event(app, &pool, machine, AlertKind::MachineJoined, title, body, event).await;
        }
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
    domain::store::JoinTokenStore::join_token_uuid(&app.store, attempt.join_token_id).await
}
