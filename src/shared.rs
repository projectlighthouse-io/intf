//! Props every page gets (Inertia shared data): who is signed in, their team and its
//! pools for the switcher, the panel's host and build. [`crate::pages::Pages`] shares them.

use domain::{
    ids::TeamId,
    machines::MachineStatus,
    store::{MachineStore, PoolStore},
};
use serde::Serialize;

use crate::{state::App, users::User};

/// The signed-in user.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
struct SharedUser {
    #[ts(type = "string")]
    uuid: domain::ids::UserUuid,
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
