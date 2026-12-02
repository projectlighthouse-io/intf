//! `/agent/join`: the agent sends one `Join`, gets one `JoinReply`, and the socket closes.
//!
//! Everything that can refuse a join without the token (protocol, name, key, token
//! state, no hub) is checked before a use of the token is spent, so a typo doesn't burn
//! a single-use token.

use std::time::Duration;

use domain::{
    activity::{Activity, Actor},
    ids::{JoinAttemptId, UserId},
    join::{JoinError, JoinErrorKind, JoinStep, JoinToken, StepState, StepStatus},
    machines::{Machine, MachineFacts, MachineKind, NewMachine, PresenceUpdate},
    pools::Pool,
    store::{JoinAttemptStore, JoinTokenStore, MachineStore, PoolStore, StoreError},
    time::Timestamp,
    types::{IpAddress, MachineName, WgPublicKey},
};
use futures_util::{SinkExt, StreamExt};
use route::IntoResponse;
use tokio_tungstenite::tungstenite::Message;

use crate::{
    client_ip::ClientIp,
    edge::Intf,
    mesh,
    rate_limit::{Feature, Subject},
    secrets,
    state::App,
    ws::{WebSocket, WebSocketUpgrade},
};

/// How long the agent has to send its `Join` after connecting.
const FIRST_MESSAGE: Duration = Duration::from_secs(10);

/// `GET /agent/join` (WebSocket). Limited per IP by `[rate_limits] join`.
pub async fn join(Intf(app): Intf, ip: ClientIp, ws: WebSocketUpgrade) -> laravel::axum::response::Response {
    let who = Subject { ip: Some(ip.0), ..Subject::default() };
    if let Err(e) = app.limits.hit(Feature::Join, &who).await {
        return crate::edge::axum_response(e.into_response());
    }
    crate::edge::axum_response(ws.on_upgrade(move |socket| handle(app, ip, socket)))
}

async fn handle(app: App, ip: ClientIp, mut socket: WebSocket) {
    let reply = match tokio::time::timeout(FIRST_MESSAGE, socket.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => match super::parse::<proto::Join>(&text) {
            Ok(join) => join_machine(&app, ip, join).await,
            Err(_) => refused("bad_request", "That isn't a join request.", None),
        },
        _ => return,
    };
    if let Ok(json) = serde_json::to_string(&reply) {
        let _ = socket.send(Message::text(json)).await;
    }
    let _ = socket.close(None).await;
}

fn refused(code: &str, message: &str, hint: Option<String>) -> proto::JoinReply {
    proto::JoinReply::Refused { code: code.to_owned(), message: message.to_owned(), hint }
}

fn refused_with(kind: &JoinErrorKind) -> proto::JoinReply {
    let code = serde_json::to_value(kind.code()).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    proto::JoinReply::Refused { code, message: kind.message(), hint: kind.hint() }
}

fn server_error(e: impl std::fmt::Display) -> proto::JoinReply {
    tracing::error!(error = %e, "join");
    refused("server_error", "Something went wrong on the server. Try again.", None)
}

fn kind(k: proto::Kind) -> MachineKind {
    match k {
        proto::Kind::Linux => MachineKind::Linux,
        proto::Kind::Mac => MachineKind::Mac,
        proto::Kind::RaspberryPi => MachineKind::RaspberryPi,
    }
}

/// Mark `step` with `status` now; earlier steps are done.
fn mark(steps: &mut [StepState], step: JoinStep, status: StepStatus, now: Timestamp) {
    for s in steps.iter_mut() {
        if s.step < step && s.status != StepStatus::Done {
            s.status = StepStatus::Done;
            s.finished_at.get_or_insert(now);
        }
        if s.step == step {
            s.started_at.get_or_insert(now);
            s.status = status;
            if matches!(status, StepStatus::Done | StepStatus::Failed) {
                s.finished_at = Some(now);
            }
        }
    }
}

/// What the request asks for, checked.
struct Checked {
    name: MachineName,
    key: WgPublicKey,
    token: JoinToken,
    pool: Pool,
    public_ip: Option<IpAddress>,
}

async fn check(app: &App, ip: ClientIp, join: &proto::Join, now: Timestamp) -> Result<Checked, proto::JoinReply> {
    if join.protocol != proto::VERSION {
        return Err(refused(
            "agent_unsupported",
            "This agent speaks an older protocol.",
            Some("Update the agent.".into()),
        ));
    }
    let name: MachineName = join.name.trim().parse().map_err(|_| {
        refused("bad_name", "Machine names are 1-63 lowercase letters, digits and '-'.", Some("Pass --name.".into()))
    })?;
    let key: WgPublicKey =
        join.public_key.parse().map_err(|_| refused("bad_key", "That isn't a WireGuard public key.", None))?;
    let hash = secrets::hash(join.token.0.trim());
    let token = match app.store.find_join_token(&hash).await {
        Ok(Some(t)) => t,
        Ok(None) => return Err(refused_with(&JoinErrorKind::TokenInvalid)),
        Err(e) => return Err(server_error(e)),
    };
    if let Some(why) = token.unusable(now) {
        return Err(refused_with(&why));
    }
    let pool = match app.store.pool_by_id(token.pool_id).await {
        Ok(Some(p)) => p,
        Ok(None) => return Err(refused_with(&JoinErrorKind::TokenInvalid)),
        Err(e) => return Err(server_error(e)),
    };
    // Seen from one of its own addresses: nothing translated it, so the address is public.
    let public_ip = join.addresses.contains(&ip.0).then_some(IpAddress(ip.0));
    if pool.hub_machine_id.is_none() && public_ip.is_none() {
        return Err(refused_with(&JoinErrorKind::NoHub));
    }
    let taken = app.store.machines(pool.id).await.map_err(server_error)?.iter().any(|m| m.machine.name == name);
    if taken {
        return Err(refused_with(&JoinErrorKind::NameTaken { name }));
    }
    Ok(Checked { name, key, token, pool, public_ip })
}

/// The whole join. Returns what to tell the agent.
pub async fn join_machine(app: &App, ip: ClientIp, join: proto::Join) -> proto::JoinReply {
    let now = Timestamp::now();
    let c = match check(app, ip, &join, now).await {
        Ok(c) => c,
        Err(reply) => return reply,
    };
    let token = match app.store.use_join_token(&c.token.token_hash, now).await {
        Ok(Ok(t)) => t,
        Ok(Err(why)) => return refused_with(&why),
        Err(e) => return server_error(e),
    };
    let attempt = match app.store.start_attempt(token.id, Some(IpAddress(ip.0)), now).await {
        Ok(a) => a,
        Err(e) => return server_error(e),
    };
    let mut steps = attempt.steps.0.clone();
    // The agent reached us and sent a valid public key.
    mark(&mut steps, JoinStep::Ipam, StepStatus::Running, now);

    let new = NewMachine {
        pool_id: c.pool.id,
        name: c.name.clone(),
        kind: kind(join.kind),
        wg_public_key: c.key.clone(),
        created_by: Some(UserId(token.created_by.0)),
        labels: token.default_labels.0.clone(),
    };
    let machine = match app.store.add_machine(new, now).await {
        Ok(m) => m,
        Err(e) => {
            let why = match e {
                StoreError::PoolFull => JoinErrorKind::PoolFull { mesh_cidr: c.pool.mesh_cidr },
                StoreError::Taken("name") => JoinErrorKind::NameTaken { name: c.name },
                StoreError::Taken(_) => JoinErrorKind::KeyInUse,
                other => return server_error(other),
            };
            return fail(app, &c.pool, (attempt.id, attempt.uuid), &mut steps, JoinStep::Ipam, why, now).await;
        }
    };
    mark(&mut steps, JoinStep::Peers, StepStatus::Running, now);

    match setup(app, &c, &machine, &join, now).await {
        Ok(credential) => {
            let is_hub = c.pool.hub_machine_id.is_none();
            // The hub has no one to handshake with yet; a spoke waits for the hub.
            mark(&mut steps, JoinStep::Handshake, if is_hub { StepStatus::Done } else { StepStatus::Running }, now);
            if let Err(e) = app.store.update_attempt(attempt.id, Some(machine.id), &steps, None).await {
                return server_error(e);
            }
            let config = config(app, machine.pool_id, &machine).await;
            super::push_pool(app, machine.pool_id).await;
            proto::JoinReply::Joined { machine: machine.uuid.0, credential: credential.into(), config }
        }
        Err(e) => server_error(e),
    }
}

/// Presence, facts, credential and (first public machine) the hub. Returns the credential.
async fn setup(
    app: &App,
    c: &Checked,
    machine: &Machine,
    join: &proto::Join,
    now: Timestamp,
) -> Result<String, StoreError> {
    let presence = PresenceUpdate {
        wg_endpoint: None,
        public_ip: c.public_ip,
        behind_nat: c.public_ip.is_none(),
        last_handshake_at: None,
    };
    app.store.record_presence(machine.id, presence, now).await?;
    app.store.save_facts(facts(machine, join, now)).await?;
    let (credential, hash) = secrets::agent_credential().map_err(|e| StoreError::Db(Box::new(e)))?;
    app.store.set_agent_secret(machine.id, &hash).await?;
    if c.pool.hub_machine_id.is_none() {
        app.store.set_hub(c.pool.id, Some(machine.id)).await?;
    }
    Ok(credential)
}

/// The facts a join or hello reports, as stored.
pub(super) fn facts(machine: &Machine, join: &proto::Join, now: Timestamp) -> MachineFacts {
    from_proto(machine, &join.facts, &join.agent_version, now)
}

pub(super) fn from_proto(machine: &Machine, f: &proto::Facts, version: &str, now: Timestamp) -> MachineFacts {
    MachineFacts {
        machine_id: machine.id,
        arch: f.arch.as_deref().and_then(|a| serde_json::from_value(serde_json::Value::String(a.to_owned())).ok()),
        os: f.os.clone(),
        kernel: f.kernel.clone(),
        agent_version: version.parse().ok(),
        cpu_cores: f.cpu_cores.and_then(|c| i32::try_from(c).ok()),
        memory_bytes: f.memory_bytes.and_then(|b| i64::try_from(b).ok()).map(domain::types::Bytes),
        disk_bytes: f.disk_bytes.and_then(|b| i64::try_from(b).ok()).map(domain::types::Bytes),
        booted_at: f.booted_at.filter(|t| *t > 0 && *t <= now.0).map(Timestamp),
        terminal_users: sqlx::types::Json(vec![]),
        reported_at: now,
    }
}

/// The machine's current config. An empty one if the pool can't be read.
pub(super) async fn config(app: &App, pool: domain::ids::PoolId, machine: &Machine) -> proto::Config {
    let loaded = async {
        let pool = app.store.pool_by_id(pool).await?.ok_or(StoreError::NotFound)?;
        let machines = app.store.machines(pool.id).await?;
        let access = mesh::Access::load(&app.store, pool.id).await?;
        Ok::<_, StoreError>(mesh::config_for(&pool, machine, &machines, &access))
    };
    loaded.await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "building a config");
        proto::Config {
            address: ipnet::IpNet::from(machine.mesh_ip.0),
            listen_port: 51820,
            forward: false,
            peers: vec![],
            firewall: None,
        }
    })
}

/// Record a failed step and say why.
async fn fail(
    app: &App,
    pool: &Pool,
    (attempt, attempt_uuid): (JoinAttemptId, domain::ids::JoinAttemptUuid),
    steps: &mut [StepState],
    step: JoinStep,
    why: JoinErrorKind,
    now: Timestamp,
) -> proto::JoinReply {
    mark(steps, step, StepStatus::Failed, now);
    let error = JoinError { step, at: now, kind: why.clone() };
    if let Err(e) = app.store.update_attempt(attempt, None, steps, Some(&error)).await {
        tracing::error!(error = %e, "recording a failed join");
    }
    let event = domain::activity::NewActivity {
        team_id: pool.team_id,
        pool_id: Some(pool.id),
        machine_id: None,
        actor: Actor::System,
        activity: Activity::MachineJoinFailed { attempt: attempt_uuid, code: why.code() },
        ip: None,
    };
    if let Err(e) = domain::store::ActivityStore::record(&app.store, event, now).await {
        tracing::error!(error = %e, "activity log");
    }
    refused_with(&why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marking_a_step_finishes_the_earlier_ones() {
        let mut steps = domain::join::JoinAttempt::initial_steps();
        mark(&mut steps, JoinStep::Peers, StepStatus::Running, Timestamp(5));
        let statuses: Vec<_> = steps.iter().map(|s| s.status).collect();
        use StepStatus::{Done, Pending, Running};
        assert_eq!(statuses, [Done, Done, Done, Running, Pending]);
        assert_eq!(steps[3].started_at, Some(Timestamp(5)));
        mark(&mut steps, JoinStep::Handshake, StepStatus::Failed, Timestamp(9));
        assert_eq!(steps[4].finished_at, Some(Timestamp(9)));
        assert_eq!(steps[3].status, Done);
    }
}
