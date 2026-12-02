//! Props every page gets (Inertia shared data): who is signed in, their team and its
//! pools for the switcher, the panel's host and build.
//!
//! Inertia's `share` sees the request as it entered the Inertia layer, before auth and
//! teams have run. So an outer layer puts an empty [`Slot`] on the request, a layer after
//! auth and teams fills it, and `share` reads it when the page renders.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
};

use auth::Auth;
use domain::{
    ids::TeamId,
    machines::MachineStatus,
    store::{MachineStore, PoolStore},
};
use route::{
    Body, FromRequestParts,
    http::{Extensions, Method, Request, Response},
};
use serde::Serialize;
use teams::CurrentTeam;
use tower::{Layer, Service};

use crate::{access::TeamRole, state::App, users::User};

/// Where the shared props wait for the page.
#[derive(Clone, Default)]
pub struct Slot(Arc<Mutex<Option<serde_json::Value>>>);

/// Put an empty slot on the request. For `MapRequestLayer`, outside the Inertia layer.
pub fn slot<B>(mut req: Request<B>) -> Request<B> {
    req.extensions_mut().insert(Slot::default());
    req
}

/// What `inertia::layer().share(...)` hands the page.
pub fn read(ext: &Extensions) -> serde_json::Value {
    ext.get::<Slot>()
        .and_then(|s| s.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
        .unwrap_or_else(|| serde_json::json!({}))
}

/// The signed-in user.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
struct SharedUser {
    #[ts(type = "string")]
    uuid: db::Uuid<User>,
    name: String,
    email: String,
    /// "SA" for the avatar.
    initials: String,
}

/// The current team.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
struct SharedTeam {
    #[ts(type = "string")]
    uuid: uuid::Uuid,
    name: String,
    /// Owners and admins may open terminals; the UI hides the way in from members.
    can_open_terminals: bool,
}

/// A pool in the switcher.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts", rename = "SharedPoolLink")]
struct PoolLink {
    uuid: domain::ids::PoolUuid,
    name: String,
    #[ts(type = "string")]
    mesh_cidr: domain::types::Cidr,
    machine_count: i64,
    offline_count: i64,
}

/// Features that exist in the UI but ship after phase 1.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
struct Features {
    alerts: bool,
    updates: bool,
    apps: bool,
}

/// A machine the command palette can find.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
struct PaletteMachine {
    uuid: domain::ids::MachineUuid,
    pool_uuid: domain::ids::PoolUuid,
    name: String,
    mesh_ip: String,
    online: bool,
    hub_name: Option<String>,
}

/// The props every page gets.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts", rename = "SharedProps")]
struct Shared {
    commit: &'static str,
    panel_host: String,
    user: Option<SharedUser>,
    team: Option<SharedTeam>,
    unread_notifications: u32,
    features: Features,
    pools: Vec<PoolLink>,
    /// Only when the palette asks for it (a partial reload of `palette`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    palette: Option<Vec<PaletteMachine>>,
    /// The bell's latest few. Only on a partial reload that asks for `notifications`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    notifications: Option<Vec<crate::handlers::notifications::NotificationRow>>,
}

/// "Sam Kim" → "SK"; "sam" → "SA".
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let letters: String = match words.as_slice() {
        [one] => one.chars().take(2).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
        [] => String::new(),
    };
    letters.to_uppercase()
}

/// `https://panel.sam.dev:8443/` → `panel.sam.dev:8443`.
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest).to_owned()
}

async fn build(app: &App, parts: &mut route::http::request::Parts) -> Shared {
    let unit = Arc::new(());
    let user = Auth::<User>::from_request_parts(parts, &unit).await.ok().and_then(|a| a.user().cloned());
    let current =
        CurrentTeam::<TeamRole>::from_request_parts(parts, &unit).await.ok().and_then(CurrentTeam::into_inner);
    let team = current.map(|m| SharedTeamOf {
        id: m.team.id,
        uuid: m.team.uuid.as_uuid(),
        name: m.team.name,
        opens_terminals: m.role.opens_terminals(),
    });
    let partial = parts.headers.get("x-inertia-partial-data").and_then(|v| v.to_str().ok());
    collect(app, user, team, partial).await
}

/// The current team, as the shared props need it.
pub struct SharedTeamOf {
    /// Internal id, for queries.
    pub id: i64,
    /// Public id.
    pub uuid: uuid::Uuid,
    /// Name.
    pub name: String,
    /// The user's role may open terminals.
    pub opens_terminals: bool,
}

impl From<&identity::teams::Membership> for SharedTeamOf {
    fn from(m: &identity::teams::Membership) -> Self {
        Self { id: m.team.id, uuid: m.team.uuid, name: m.team.name.clone(), opens_terminals: m.role.opens_terminals() }
    }
}

/// Every shared prop, as JSON, for `user` and their current `team`. `partial` is the
/// `X-Inertia-Partial-Data` header: `palette` and `notifications` are only there when it asks.
pub async fn props(
    app: &App,
    user: Option<User>,
    team: Option<SharedTeamOf>,
    partial: Option<&str>,
) -> serde_json::Value {
    serde_json::to_value(collect(app, user, team, partial).await).unwrap_or_else(|_| serde_json::json!({}))
}

async fn collect(app: &App, user: Option<User>, current: Option<SharedTeamOf>, partial: Option<&str>) -> Shared {
    let asks = |prop: &str| partial.is_some_and(|v| v.split(',').any(|p| p.trim() == prop));
    let (wants_palette, wants_notifications) = (asks("palette"), asks("notifications"));
    let unread = match &user {
        Some(u) => domain::store::NotificationStore::unread_notifications(&app.store, domain::ids::UserId(u.id))
            .await
            .unwrap_or(0),
        None => 0,
    };
    let notifications = match (&user, wants_notifications) {
        (Some(u), true) => Some(crate::handlers::notifications::latest(app, u.id).await),
        _ => None,
    };

    let mut pools = Vec::new();
    let mut palette = None;
    if let Some(team) = &current {
        let summaries = app.store.pools(TeamId(team.id)).await.unwrap_or_default();
        if wants_palette {
            let mut found = Vec::new();
            for p in &summaries {
                let Ok(Some(pool)) = app.store.find_pool(p.uuid).await else { continue };
                let machines = app.store.machines(pool.id).await.unwrap_or_default();
                let hub = pool
                    .hub_machine_id
                    .and_then(|id| machines.iter().find(|m| m.machine.id == id))
                    .map(|m| m.machine.name.to_string());
                found.extend(machines.iter().map(|m| PaletteMachine {
                    uuid: m.machine.uuid,
                    pool_uuid: pool.uuid,
                    name: m.machine.name.to_string(),
                    mesh_ip: m.machine.mesh_ip.to_string(),
                    online: m.machine.status == MachineStatus::Online,
                    hub_name: hub.clone().filter(|h| *h != m.machine.name.as_str()),
                }));
            }
            palette = Some(found);
        }
        pools = summaries
            .into_iter()
            .map(|p| PoolLink {
                uuid: p.uuid,
                name: p.name,
                mesh_cidr: p.mesh_cidr,
                machine_count: p.machine_count,
                offline_count: p.offline_count,
            })
            .collect();
    }
    Shared {
        commit: env!("INTF_COMMIT"),
        panel_host: host(&app.cfg.app.url),
        user: user.map(|u| {
            let name = u.name.clone().unwrap_or_else(|| u.email.clone());
            SharedUser { uuid: u.uuid, initials: initials(&name), name, email: u.email }
        }),
        team: current.map(|t| SharedTeam { uuid: t.uuid, name: t.name, can_open_terminals: t.opens_terminals }),
        unread_notifications: u32::try_from(unread).unwrap_or(u32::MAX),
        features: Features { alerts: true, updates: false, apps: false },
        pools,
        palette,
        notifications,
    }
}

/// Fills the slot for page visits (GET). Goes after the auth and teams layers.
#[derive(Clone)]
pub struct FillLayer(pub App);

impl<S> Layer<S> for FillLayer {
    type Service = Fill<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Fill { inner, app: self.0.clone() }
    }
}

/// Service made by [`FillLayer`].
#[derive(Clone)]
pub struct Fill<S> {
    inner: S,
    app: App,
}

impl<S, B> Service<Request<B>> for Fill<S>
where
    S: Service<Request<B>, Response = Response<Body>, Error = Infallible> + Clone + Send + 'static,
    S::Future: Send,
    B: Send + 'static,
{
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let clone = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, clone);
        let app = self.app.clone();
        Box::pin(async move {
            // Only page visits render with shared props; skip the work for forms and agents.
            if req.method() != Method::GET {
                return inner.call(req).await;
            }
            let (mut parts, body) = req.into_parts();
            if let Some(slot) = parts.extensions.get::<Slot>().cloned() {
                let shared = build(&app, &mut parts).await;
                if let Ok(value) = serde_json::to_value(shared) {
                    *slot.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
                }
            }
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn initials_and_host() {
        assert_eq!(super::initials("Sam Kim"), "SK");
        assert_eq!(super::initials("sam"), "SA");
        assert_eq!(super::initials("Ada M. Lovelace"), "AL");
        assert_eq!(super::host("https://panel.sam.dev:8443/x"), "panel.sam.dev:8443");
        assert_eq!(super::host("http://localhost:3000"), "localhost:3000");
    }
}
