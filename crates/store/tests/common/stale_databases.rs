//! Dropping test databases left behind. Each Postgres test makes a database `intf_t_<uuid v7>`
//! and nothing drops it when the test ends (its pool outlives the test body). The uuid holds
//! its creation time, so the first test in a process drops every `intf_t_` database older than
//! an hour: never one a test running now could be using. Shared by the store, server and
//! identity test harnesses (`#[path]`).

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Older than this, a test database is left over.
const STALE: Duration = Duration::from_secs(3600);

/// Drop left-over test databases, once per process. Errors are ignored: another process may be
/// dropping the same ones.
pub async fn drop_stale(admin: &sqlx::PgPool) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let cutoff = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").saturating_sub(STALE).as_secs();
    let names: Vec<String> = sqlx::query_scalar("SELECT datname FROM pg_database WHERE datname LIKE 'intf\\_t\\_%'")
        .fetch_all(admin)
        .await
        .unwrap_or_default();
    for name in names {
        let created = name
            .strip_prefix("intf_t_")
            .and_then(|hex| uuid::Uuid::parse_str(hex).ok())
            .and_then(|id| id.get_timestamp())
            .map(|t| t.to_unix().0);
        if created.is_some_and(|secs| secs < cutoff) {
            let drop = format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)");
            let _ = sqlx::query(sqlx::AssertSqlSafe(drop)).execute(admin).await;
        }
    }
}
