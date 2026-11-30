//! Adding a machine: a one-time install command, live join progress, and the joined or
//! failed page afterwards.

use std::time::Duration;

use domain::{
    ids::{JoinAttemptUuid, JoinTokenUuid, MachineUuid, UserId},
    join::{JoinAttempt, JoinAttemptStatus, JoinStep, JoinTokenKind, NewJoinToken, StepState, StepStatus},
    machines::{MachineKind, MachineStatus},
    store::{JoinAttemptStore, JoinTokenStore, MachineStore, MeshLinkStore},
    time::{Rfc3339, Timestamp},
    types::{Label, Slug},
};
use route::{Body, Cx, IntoResponse, Json, Path, Query, Redirect, http::Response, http::StatusCode};
use serde::{Deserialize, Serialize};
use session::Session;
use validate::{Valid, Validate};

use super::{invalid, server_error};
use crate::{
    access::{ManagePool, PoolAccess},
    secrets,
    state::App,
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// How long the install command works.
const TOKEN_TTL: Duration = Duration::from_secs(15 * 60);

/// What the Add-machine page has chosen, kept in the session per pool. The secret is
/// here because the page must show it again on reload; the session lives server-side.
#[derive(Serialize, Deserialize, Clone)]
struct Draft {
    token: JoinTokenUuid,
    secret: String,
    name: String,
    kind: MachineKind,
    labels: Vec<Label>,
    /// Its join ended and the result was shown: the next visit gets a new command, keeping
    /// these values for a retry.
    #[serde(default)]
    done: bool,
}

fn draft_key(pool: &domain::pools::Pool) -> String {
    format!("add_machine.{}", pool.uuid)
}

/// The pool, for the header.
#[derive(Serialize)]
pub struct PoolLink {
    uuid: domain::ids::PoolUuid,
    name: String,
    slug: Slug,
}

/// The install command's token, shown in full only on this page.
#[derive(Serialize)]
pub struct TokenView {
    value: String,
    preview: String,
    expires_at: Rfc3339,
    single_use: bool,
}

/// What the step lines mention.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "join.ts")]
pub struct JoinFacts {
    source_ip: Option<String>,
    agent_version: Option<String>,
    public_key: Option<String>,
    mesh_ip: Option<String>,
    mesh_cidr: String,
    peers: Vec<String>,
    hub_name: String,
    hub_latency_ms: Option<f64>,
}

/// One line of the join log.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "join.ts")]
pub struct LogLine {
    time: Rfc3339,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    tone: Option<LogTone>,
}

/// How a log line is drawn.
#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "join.ts")]
pub enum LogTone {
    /// The step running now.
    Current,
    /// The step that failed.
    Error,
}

/// A step, with times as ISO strings.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "join.ts", rename = "StepState")]
pub struct StepView {
    step: JoinStep,
    status: StepStatus,
    started_at: Option<Rfc3339>,
    finished_at: Option<Rfc3339>,
}

/// Why a join failed, for the failed page.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "join.ts", rename = "JoinError")]
pub struct ErrorView {
    code: String,
    step: JoinStep,
    after_secs: Option<u32>,
}

/// A join attempt as the pages show it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "join.ts", rename = "JoinAttempt")]
pub struct AttemptView {
    uuid: JoinAttemptUuid,
    machine_uuid: Option<MachineUuid>,
    machine_name: String,
    kind: MachineKind,
    steps: Vec<StepView>,
    facts: JoinFacts,
    log: Vec<LogLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    error: Option<ErrorView>,
}

fn step_text(s: &StepState) -> &'static str {
    match (s.step, s.status) {
        (JoinStep::Connected, _) => "Agent connected with the token",
        (JoinStep::Keys, _) => "WireGuard keys made on the machine",
        (JoinStep::Ipam, StepStatus::Failed) => "Couldn't give it a mesh address",
        (JoinStep::Ipam, _) => "Mesh address assigned",
        (JoinStep::Peers, _) => "Peers told about it",
        (JoinStep::Handshake, StepStatus::Running) => "Waiting for the first handshake with the hub",
        (JoinStep::Handshake, StepStatus::Failed) => "No handshake with the hub",
        (JoinStep::Handshake, _) => "Handshake with the hub: on the mesh",
    }
}

async fn attempt_view(
    app: &App,
    pool: &domain::pools::Pool,
    attempt: &JoinAttempt,
    fallback_name: &str,
    fallback_kind: MachineKind,
) -> AttemptView {
    let machines = app.store.machines(pool.id).await.unwrap_or_default();
    let machine =
        attempt.machine_id.and_then(|id| machines.iter().find(|m| m.machine.id == id).map(|m| m.machine.clone()));
    let machine = match (machine, attempt.machine_id) {
        (Some(m), _) => Some(m),
        // Removed since: read it anyway, for the record.
        (None, Some(_)) => None,
        (None, None) => None,
    };
    let facts = match &machine {
        Some(m) => app.store.facts(m.id).await.ok().flatten(),
        None => None,
    };
    let hub = pool.hub_machine_id.and_then(|id| machines.iter().find(|m| m.machine.id == id));
    let latency = match (&machine, hub) {
        (Some(m), Some(h)) => {
            let pair = domain::mesh::MachinePair::new(m.id, h.machine.id);
            app.store
                .links(pool.id)
                .await
                .ok()
                .and_then(|ls| {
                    ls.into_iter().find(|l| pair.is_some_and(|p| p.a() == l.machine_a_id && p.b() == l.machine_b_id))
                })
                .and_then(|l| l.latency_ms)
                .map(|ms| ms.0)
        }
        _ => None,
    };
    let steps: Vec<StepView> = attempt
        .steps
        .0
        .iter()
        .map(|s| StepView {
            step: s.step,
            status: s.status,
            started_at: s.started_at.map(Rfc3339),
            finished_at: s.finished_at.map(Rfc3339),
        })
        .collect();
    let log = attempt
        .steps
        .0
        .iter()
        .filter(|s| s.status != StepStatus::Pending)
        .map(|s| LogLine {
            time: Rfc3339(s.finished_at.or(s.started_at).unwrap_or(attempt.created_at)),
            text: step_text(s).to_owned(),
            tone: match s.status {
                StepStatus::Running => Some(LogTone::Current),
                StepStatus::Failed => Some(LogTone::Error),
                _ => None,
            },
        })
        .collect();
    let error = attempt.last_error.as_ref().map(|e| ErrorView {
        code: serde_json::to_value(e.0.kind.code())
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
        step: e.0.step,
        after_secs: match &e.0.kind {
            domain::join::JoinErrorKind::HandshakeTimeout { after, .. }
            | domain::join::JoinErrorKind::TimedOut { after } => Some(after.0),
            _ => None,
        },
    });
    AttemptView {
        uuid: attempt.uuid,
        machine_uuid: machine.as_ref().map(|m| m.uuid),
        machine_name: machine.as_ref().map_or_else(|| fallback_name.to_owned(), |m| m.name.to_string()),
        kind: machine.as_ref().map_or(fallback_kind, |m| m.kind),
        steps,
        facts: JoinFacts {
            source_ip: attempt.source_ip.map(|ip| ip.to_string()),
            agent_version: facts.as_ref().and_then(|f| f.agent_version.as_ref().map(ToString::to_string)),
            public_key: machine.as_ref().map(|m| m.wg_public_key.to_string()),
            mesh_ip: machine.as_ref().map(|m| m.mesh_ip.to_string()),
            mesh_cidr: pool.mesh_cidr.to_string(),
            peers: machines
                .iter()
                .filter(|m| Some(m.machine.id) != machine.as_ref().map(|x| x.id))
                .map(|m| m.machine.name.to_string())
                .collect(),
            hub_name: hub.map(|h| h.machine.name.to_string()).unwrap_or_default(),
            hub_latency_ms: latency,
        },
        log,
        error,
    }
}

/// Props for `machines/create`.
#[derive(Serialize)]
pub struct CreatePage {
    pool: PoolLink,
    token: TokenView,
    install_url: String,
    name: String,
    kind: MachineKind,
    labels: Vec<Label>,
    attempt: Option<AttemptView>,
}

/// `?fresh=1`: a new install command even if the last one is still on screen.
#[derive(Deserialize)]
pub struct CreateQuery {
    #[serde(default)]
    fresh: Option<String>,
}

/// `GET /pools/{pool}/machines/create`. Owners and admins: it makes a join token.
///
/// The page keeps its command while the token still works or has a join to show (the
/// page polls while the machine joins); `?fresh=1` or an unused, expired token gets a new one.
pub async fn create(
    cx: Cx<App>,
    access: ManagePool,
    session: Session,
    Query(q): Query<CreateQuery>,
) -> Result<inertia::Page<CreatePage>> {
    let pool = &access.pool;
    let now = Timestamp::now();
    let key = draft_key(pool);
    let kept: Option<Draft> = session.get(&key).ok().flatten();
    let reusable = match (&kept, q.fresh.is_some()) {
        (Some(d), false) if !d.done => match cx.store.find_join_token_by_uuid(d.token).await.map_err(server_error)? {
            Some(t) if t.pool_id == pool.id => {
                let has_attempt = cx.store.token_attempt(t.id).await.map_err(server_error)?.is_some();
                (t.unusable(now).is_none() || has_attempt).then_some(t)
            }
            _ => None,
        },
        _ => None,
    };
    let (draft, token) = match (kept, reusable) {
        (Some(d), Some(t)) => (d, t),
        // Expired unused, asked for, or none yet: a fresh command.
        (old, _) => {
            let count = cx.store.machines(pool.id).await.map_err(server_error)?.len();
            let secret = secrets::join_token().map_err(server_error)?;
            let new = NewJoinToken {
                pool_id: pool.id,
                name: "Add machine".into(),
                prefix: secret.prefix,
                token_hash: secret.hash,
                kind: JoinTokenKind::SingleUse,
                max_uses: 1,
                default_labels: old.as_ref().map(|d| d.labels.clone()).unwrap_or_default(),
                expires_at: now.plus(TOKEN_TTL),
                created_by: UserId(access.user.id),
            };
            let token = cx.store.create_join_token(new, now).await.map_err(server_error)?;
            let draft = Draft {
                token: token.uuid,
                secret: secret.secret,
                name: old.as_ref().map_or_else(|| format!("machine-{}", count + 1), |d| d.name.clone()),
                kind: old.as_ref().map_or(MachineKind::Linux, |d| d.kind),
                labels: old.map(|d| d.labels).unwrap_or_default(),
                done: false,
            };
            if let Err(e) = session.insert(&key, &draft) {
                tracing::error!(error = %e, "keeping the add-machine draft");
            }
            (draft, token)
        }
    };
    let attempt = match cx.store.token_attempt(token.id).await.map_err(server_error)? {
        Some(a) => Some(attempt_view(&cx, pool, &a, &draft.name, draft.kind).await),
        None => None,
    };
    Ok(inertia::render(
        "machines/create",
        CreatePage {
            pool: PoolLink { uuid: pool.uuid, name: pool.name.clone(), slug: pool.slug.clone() },
            token: TokenView {
                preview: format!("{}…", token.prefix.0),
                value: draft.secret.clone(),
                expires_at: Rfc3339(token.expires_at),
                single_use: true,
            },
            install_url: format!("{}/install.sh", cx.cfg.app.url.trim_end_matches('/')),
            name: draft.name,
            kind: draft.kind,
            labels: draft.labels,
            attempt,
        },
    ))
}

/// `PATCH /pools/{pool}/join-tokens/current`.
#[derive(Deserialize, Validate)]
pub struct DraftForm {
    /// What it is.
    pub kind: MachineKind,
    /// Its name.
    #[validate(max = 63)]
    pub name: String,
    /// Labels for it.
    #[serde(default)]
    #[validate(max = 20)]
    pub labels: Vec<String>,
}

/// `PATCH /pools/{pool}/join-tokens/current`: the page's choices, so the join gets the
/// labels (the name and kind go in the command).
pub async fn update_draft(
    cx: Cx<App>,
    access: ManagePool,
    session: Session,
    input: Valid<Json<DraftForm>>,
) -> Result<Redirect> {
    let pool = &access.pool;
    let key = draft_key(pool);
    let Some(mut draft) = session.get::<Draft>(&key).ok().flatten() else {
        return Err(StatusCode::NOT_FOUND.into_response());
    };
    let labels = input
        .labels
        .iter()
        .map(|l| l.trim().parse::<Slug>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| invalid("labels", "Labels are lowercase letters, digits and '-'."))?;
    if let Some(t) = cx.store.find_join_token_by_uuid(draft.token).await.map_err(server_error)? {
        cx.store.set_token_labels(t.id, &labels).await.map_err(server_error)?;
    }
    draft.name = input.name.trim().to_owned();
    draft.kind = input.kind;
    draft.labels = labels;
    session.insert(&key, &draft).map_err(server_error)?;
    Ok(Redirect::to(format!("/pools/{}/machines/create", pool.uuid)))
}

/// `{attempt}` in the path.
#[derive(Deserialize)]
pub struct AttemptPath {
    attempt: JoinAttemptUuid,
}

async fn own_attempt(cx: &App, pool: &domain::pools::Pool, uuid: JoinAttemptUuid) -> Result<JoinAttempt> {
    let attempt =
        cx.store.attempt(uuid).await.map_err(server_error)?.ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
    // The attempt's token must be this pool's.
    let tokens = cx.store.join_tokens(pool.id).await.map_err(server_error)?;
    if tokens.iter().any(|t| t.id == attempt.join_token_id) {
        Ok(attempt)
    } else {
        Err(StatusCode::NOT_FOUND.into_response())
    }
}

/// Props for `machines/joined` and `machines/join-failed`.
#[derive(Serialize)]
pub struct ResultPage {
    pool: PoolLink,
    attempt: AttemptView,
    wg_port: u16,
}

/// `GET /pools/{pool}/join-attempts/{attempt}`: joined, failed, or back to the live page.
pub async fn show(
    cx: Cx<App>,
    access: PoolAccess,
    session: Session,
    Path(AttemptPath { attempt }): Path<AttemptPath>,
) -> Result<std::result::Result<inertia::Page<ResultPage>, Redirect>> {
    let pool = &access.pool;
    let a = own_attempt(&cx, pool, attempt).await?;
    let component = match a.status() {
        JoinAttemptStatus::Succeeded => "machines/joined",
        JoinAttemptStatus::Failed => "machines/join-failed",
        JoinAttemptStatus::InProgress => return Ok(Err(Redirect::to(format!("/pools/{}/machines/create", pool.uuid)))),
    };
    finish_draft(&cx, &session, pool, &a).await;
    let view = attempt_view(&cx, pool, &a, "machine", MachineKind::Linux).await;
    Ok(Ok(inertia::render(
        component,
        ResultPage {
            pool: PoolLink { uuid: pool.uuid, name: pool.name.clone(), slug: pool.slug.clone() },
            attempt: view,
            wg_port: pool.wg_port.0,
        },
    )))
}

/// The join behind the page's draft has ended and its result is on screen, so Add machine
/// starts over: from scratch after a success, with the same name and labels after a failure.
async fn finish_draft(cx: &App, session: &Session, pool: &domain::pools::Pool, a: &domain::join::JoinAttempt) {
    let key = draft_key(pool);
    let Some(mut draft) = session.get::<Draft>(&key).ok().flatten() else { return };
    let token = cx.store.find_join_token_by_uuid(draft.token).await.ok().flatten();
    if token.is_none_or(|t| t.id != a.join_token_id) {
        return;
    }
    if a.status() == JoinAttemptStatus::Succeeded {
        session.remove(&key);
        return;
    }
    draft.done = true;
    if let Err(e) = session.insert(&key, &draft) {
        tracing::error!(error = %e, "finishing the add-machine draft");
    }
}

/// `POST …/join-attempts/{attempt}/retry`: a new install command.
pub async fn retry(
    cx: Cx<App>,
    access: ManagePool,
    Path(AttemptPath { attempt }): Path<AttemptPath>,
) -> Result<Redirect> {
    own_attempt(&cx, &access.pool, attempt).await?;
    Ok(Redirect::to(format!("/pools/{}/machines/create?fresh=1", access.pool.uuid)))
}

/// `DELETE …/join-attempts/{attempt}`: give up on it; a machine it left behind is removed.
pub async fn dismiss(
    cx: Cx<App>,
    access: ManagePool,
    Path(AttemptPath { attempt }): Path<AttemptPath>,
) -> Result<Redirect> {
    let a = own_attempt(&cx, &access.pool, attempt).await?;
    if let Some(id) = a.machine_id {
        let failed = cx
            .store
            .machines(access.pool.id)
            .await
            .map_err(server_error)?
            .into_iter()
            .any(|m| m.machine.id == id && m.machine.status == MachineStatus::JoinFailed);
        if failed {
            cx.store.remove_machine(id, Timestamp::now()).await.map_err(server_error)?;
            crate::agents::push_pool(&cx, access.pool.id).await;
        }
    }
    Ok(Redirect::to(format!("/pools/{}", access.pool.uuid)))
}

/// `GET /install.sh`: what the Add-machine command runs. Installs the agent from this
/// panel, joins, and keeps it running under systemd.
pub async fn install_script(cx: Cx<App>) -> Response<Body> {
    let script =
        include_str!("../../../../resources/install.sh").replace("__SERVER__", cx.cfg.app.url.trim_end_matches('/'));
    let mut res = script.into_response();
    res.headers_mut().insert(
        route::http::header::CONTENT_TYPE,
        route::http::HeaderValue::from_static("text/x-shellscript; charset=utf-8"),
    );
    res
}
