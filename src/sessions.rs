//! A user's signed-in browsers, from Laravel's `sessions` table (its `database` session driver
//! keeps who, from where and when on each row): listing them, signing one or all others out, and
//! pruning expired rows.
//!
//! Laravel's table has no id that's safe to show: `id` is the session id, the credential in the
//! cookie. So each session carries a public id of its own in its payload ([`PUBLIC_ID`], put
//! there by [`PublicId`]); Laravel keeps a session's data when it gives the session a new id (at
//! sign-in), so the browser list id stays. See docs/models-plan.md, "Sessions on Laravel's table".

use laravel::{
    http::{Middleware, Next, Request, Response},
    session::Session,
    time::Timestamp,
};

use crate::models::SessionRow;

/// The session key holding the session's public id (a UUID string): names the browser in the
/// browser list and its URLs. Read it to tell the current browser.
pub const PUBLIC_ID: &str = "_public_id";

/// One signed-in browser.
#[derive(Debug, Clone)]
pub struct Device {
    /// The session's public id (the session id itself never leaves the cookie).
    pub public_id: uuid::Uuid,
    /// The browser's `User-Agent`.
    pub user_agent: Option<String>,
    /// Where it was last seen from.
    pub ip: Option<String>,
    /// Unix seconds.
    pub last_seen_at: i64,
}

/// Gives every session a public id ([`PUBLIC_ID`]) if it has none yet. After `StartSession`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PublicId;

impl Middleware for PublicId {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if let Some(session) = request.extension::<Session>()
            && current(session).is_none()
        {
            session.put(PUBLIC_ID, uuid::Uuid::now_v7().to_string());
        }
        Ok(next.run(request).await)
    }
}

/// The public id of `session`.
pub fn current(session: &Session) -> Option<uuid::Uuid> {
    session.get::<String>(PUBLIC_ID).and_then(|id| id.parse().ok())
}

/// The public id in a stored payload (Laravel's session JSON; sessions aren't encrypted, see
/// `web::SessionSettings`).
fn public_id_of(payload: &str) -> Option<uuid::Uuid> {
    let attributes: serde_json::Value = serde_json::from_str(payload).ok()?;
    attributes.get(PUBLIC_ID)?.as_str()?.parse().ok()
}

/// The last activity before which a session has expired: Laravel's rule (now − the lifetime).
fn idle_since() -> Timestamp {
    let lifetime = *laravel::config().session.lifetime;
    Timestamp::now().checked_sub(lifetime).unwrap_or(Timestamp::MIN)
}

/// `user`'s live sessions, newest activity first.
///
/// # Errors
/// The database.
pub async fn list(user: i64) -> laravel::Result<Vec<Device>> {
    let rows = SessionRow::query()
        .filter(SessionRow::user_id.eq(user) & SessionRow::last_activity.ge(idle_since()))
        .order_by(SessionRow::last_activity.desc())
        .get()
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            Some(Device {
                public_id: public_id_of(&row.payload)?,
                user_agent: row.user_agent,
                ip: row.ip_address,
                last_seen_at: domain::time::Timestamp::from(row.last_activity).secs(),
            })
        })
        .collect())
}

/// Sign `user` out of the browser with this public id, and clear their "remember me" token
/// (or the browser would sign back in). `false` if no such session of theirs.
///
/// # Errors
/// The database.
pub async fn end(user: i64, public_id: uuid::Uuid) -> laravel::Result<bool> {
    let rows = SessionRow::query().filter(SessionRow::user_id.eq(user)).get().await?;
    let Some(row) = rows.into_iter().find(|row| public_id_of(&row.payload) == Some(public_id)) else {
        return Ok(false);
    };
    let done = SessionRow::query().filter(SessionRow::id.eq(row.id) & SessionRow::user_id.eq(user)).delete().await?;
    if done > 0 {
        crate::users::forget_remember_token(user).await?;
    }
    Ok(done > 0)
}

/// Sign `user` out everywhere but the session `keep` (a session id, as `Session::id` gives),
/// and clear their "remember me" token. Returns how many sessions ended.
///
/// # Errors
/// The database.
pub async fn end_others(user: i64, keep: Option<&str>) -> laravel::Result<u64> {
    let mine = SessionRow::user_id.eq(user);
    let query = match keep {
        Some(keep) => SessionRow::query().filter(mine & SessionRow::id.ne(keep)),
        None => SessionRow::query().filter(mine),
    };
    let done = query.delete().await?;
    crate::users::forget_remember_token(user).await?;
    Ok(done)
}

/// Delete expired sessions, as Laravel's session lottery does. Returns how many.
///
/// # Errors
/// The database.
pub async fn prune() -> laravel::Result<u64> {
    SessionRow::query().filter(SessionRow::last_activity.lt(idle_since())).delete().await
}
