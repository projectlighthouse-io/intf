//! A user's signed-in browsers, from the `sessions` table ([`crate::session_store`] keeps who,
//! from where and when on each row): listing them, and signing one or all others out.

use domain::ids::StoredUuid;
use store::{Pool, run};

/// One signed-in browser.
#[derive(Debug, Clone)]
pub struct Device {
    /// The row's public id (the session id itself never leaves the cookie).
    pub public_id: uuid::Uuid,
    /// The browser's `User-Agent`.
    pub user_agent: Option<String>,
    /// Where it was last seen from.
    pub ip: Option<String>,
    /// Unix seconds.
    pub last_seen_at: i64,
}

fn now() -> i64 {
    domain::time::Timestamp::now().secs()
}

/// `user`'s live sessions, newest activity first.
///
/// # Errors
/// The database.
pub async fn list(pool: &Pool, user: i64) -> Result<Vec<Device>, sqlx::Error> {
    type Row = (Option<StoredUuid>, Option<String>, Option<String>, Option<i64>);
    let rows: Vec<Row> = run!(pool, |p| {
        sqlx::query_as(
            "SELECT public_id, user_agent, ip, last_seen_at FROM sessions \
             WHERE user_id = $1 AND expires_at > $2 ORDER BY last_seen_at DESC",
        )
        .bind(user)
        .bind(now())
        .fetch_all(p)
        .await
    })?;
    Ok(rows
        .into_iter()
        .filter_map(|(public_id, user_agent, ip, last_seen_at)| {
            Some(Device { public_id: public_id?.0, user_agent, ip, last_seen_at: last_seen_at.unwrap_or(0) })
        })
        .collect())
}

/// Sign `user` out of the browser with this public id, and clear their "remember me" token
/// (or the browser would sign back in). `false` if no such session of theirs.
///
/// # Errors
/// The database.
pub async fn end(pool: &Pool, user: i64, public_id: uuid::Uuid) -> Result<bool, sqlx::Error> {
    let done = run!(pool, |p| {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND public_id = $2")
            .bind(user)
            .bind(StoredUuid(public_id))
            .execute(p)
            .await
            .map(|r| r.rows_affected())
    })?;
    if done > 0 {
        forget_remember_token(pool, user).await?;
    }
    Ok(done > 0)
}

/// Sign `user` out everywhere but the session with public id `keep`, and clear their
/// "remember me" token. Returns how many sessions ended.
///
/// # Errors
/// The database.
pub async fn end_others(pool: &Pool, user: i64, keep: Option<uuid::Uuid>) -> Result<u64, sqlx::Error> {
    let done = run!(pool, |p| {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND (public_id IS NULL OR public_id <> $2)")
            .bind(user)
            .bind(StoredUuid(keep.unwrap_or_else(uuid::Uuid::nil)))
            .execute(p)
            .await
            .map(|r| r.rows_affected())
    })?;
    forget_remember_token(pool, user).await?;
    Ok(done)
}

async fn forget_remember_token(pool: &Pool, user: i64) -> Result<(), sqlx::Error> {
    run!(pool, |p| {
        sqlx::query("UPDATE users SET remember_token = NULL WHERE id = $1").bind(user).execute(p).await.map(drop)
    })
}
