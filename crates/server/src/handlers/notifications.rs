//! The bell: a person's notifications, the full list, and marking them read.

use std::sync::Arc;

use domain::{
    alerts::{Notification, NotificationTone},
    ids::{NotificationUuid, UserId},
    store::NotificationStore,
    time::{Rfc3339, Timestamp},
};
use route::{
    Body, Cx, FromRequestParts, Json, Query, Redirect,
    http::{Response, header, request::Parts},
};
use serde::{Deserialize, Serialize};

use super::server_error;
use crate::{state::App, users::User};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Notifications per page.
const PAGE: i64 = 30;

/// A notification as the bell and the list show it.
#[derive(Serialize, Clone, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
pub struct NotificationRow {
    uuid: NotificationUuid,
    title: String,
    body: Option<String>,
    /// In-app path.
    link: Option<String>,
    tone: NotificationTone,
    read: bool,
    at: Rfc3339,
}

impl From<Notification> for NotificationRow {
    fn from(n: Notification) -> Self {
        Self {
            uuid: n.uuid,
            title: n.title,
            body: n.body,
            link: n.link,
            tone: n.tone,
            read: n.read_at.is_some(),
            at: Rfc3339(n.created_at),
        }
    }
}

/// The latest few, for the bell's panel.
pub async fn latest(app: &App, user: i64) -> Vec<NotificationRow> {
    app.store.notifications(UserId(user), None, 8).await.unwrap_or_default().into_iter().map(Into::into).collect()
}

/// Props for `notifications/index`.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "shared.ts")]
pub struct NotificationsPage {
    items: Vec<NotificationRow>,
    has_older: bool,
}

/// `?before=`.
#[derive(Deserialize)]
pub struct PageQuery {
    #[serde(default)]
    before: Option<NotificationUuid>,
}

/// `GET /notifications`.
pub async fn index(
    cx: Cx<App>,
    auth::Authed(user): auth::Authed<User>,
    Query(q): Query<PageQuery>,
) -> Result<inertia::Page<NotificationsPage>> {
    let mut items = cx.store.notifications(UserId(user.id), q.before, PAGE + 1).await.map_err(server_error)?;
    let has_older = items.len() > usize::try_from(PAGE).unwrap_or(usize::MAX);
    items.truncate(usize::try_from(PAGE).unwrap_or(usize::MAX));
    Ok(inertia::render(
        "notifications/index",
        NotificationsPage { items: items.into_iter().map(Into::into).collect(), has_older },
    ))
}

/// The page the request came from (same origin only), to go back to.
pub struct Back(String);

impl FromRequestParts<App> for Back {
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self> {
        let origin = app.cfg.app.url.trim_end_matches('/');
        let back = parts
            .headers
            .get(header::REFERER)
            .and_then(|v| v.to_str().ok())
            .and_then(|r| r.strip_prefix(origin))
            .filter(|p| p.starts_with('/') && !p.starts_with("//"))
            .unwrap_or("/notifications");
        Ok(Self(back.to_owned()))
    }
}

/// `POST /notifications/read`: one (`uuid`) or all.
#[derive(Deserialize)]
pub struct ReadForm {
    #[serde(default)]
    uuid: Option<NotificationUuid>,
}

/// `POST /notifications/read`. Back to where it was clicked.
pub async fn read(
    cx: Cx<App>,
    auth::Authed(user): auth::Authed<User>,
    Back(back): Back,
    Json(form): Json<ReadForm>,
) -> Result<Redirect> {
    cx.store.mark_read(UserId(user.id), form.uuid, Timestamp::now()).await.map_err(server_error)?;
    Ok(Redirect::to(back))
}
