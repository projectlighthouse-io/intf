//! Laravel's sessions, kept in our `sessions` table (the one the toolkit's session crate used),
//! so the browser list keeps its columns: who, from where, last seen. Registered as the
//! `intf` session driver; the session swap turns it on.
//!
//! `expires_at` is when an idle session ends (now + lifetime at each write); `data` holds
//! Laravel's payload. A new session row gets a `public_id`, which names it in URLs and JSON;
//! the session id itself never leaves the cookie.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use laravel::session::{Identity, SessionStore, Write};
use store::{Pool, run};

/// The `intf` session driver.
#[derive(Clone)]
pub struct Sessions(pub Pool);

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn secs(d: Duration) -> i64 {
    i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
}

impl SessionStore for Sessions {
    async fn read(&self, id: &str, _lifetime: Duration) -> laravel::Result<Option<String>> {
        let data: Option<Vec<u8>> = run!(&self.0, |p| {
            sqlx::query_scalar("SELECT data FROM sessions WHERE id = $1 AND expires_at > $2")
                .bind(id)
                .bind(now())
                .fetch_optional(p)
                .await
        })?;
        // A row the toolkit wrote isn't Laravel's payload: start over (the cookie fallback
        // carries the sign-in across; see the session swap).
        Ok(data.and_then(|d| String::from_utf8(d).ok()).filter(|d| d.starts_with('{')))
    }

    async fn write(
        &self,
        id: &str,
        payload: String,
        lifetime: Duration,
        identity: &Identity,
        write: Write,
    ) -> laravel::Result<()> {
        let user = identity.user_id().and_then(serde_json::Value::as_i64);
        let ip = identity.ip_address().map(|ip| ip.to_string());
        let ua = identity.user_agent().map(str::to_owned);
        let (now, expires) = (now(), now().saturating_add(secs(lifetime)));
        let data = payload.into_bytes();
        match write {
            // Only a session that's still there: a request in flight during a sign-out can't
            // bring it back.
            Write::Existing => run!(&self.0, |p| {
                sqlx::query(
                    "UPDATE sessions SET data = $1, expires_at = $2, user_id = $3, user_agent = $4, ip = $5, \
                     last_seen_at = $6 WHERE id = $7",
                )
                .bind(&data)
                .bind(expires)
                .bind(user)
                .bind(&ua)
                .bind(&ip)
                .bind(now)
                .bind(id)
                .execute(p)
                .await
                .map(drop)
            })?,
            Write::New => run!(&self.0, |p| {
                sqlx::query(
                    "INSERT INTO sessions (id, data, expires_at, user_id, public_id, user_agent, ip, last_seen_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data, expires_at = excluded.expires_at, \
                     user_id = excluded.user_id, user_agent = excluded.user_agent, ip = excluded.ip, \
                     last_seen_at = excluded.last_seen_at",
                )
                .bind(id)
                .bind(&data)
                .bind(expires)
                .bind(user)
                .bind(uuid::Uuid::now_v7())
                .bind(&ua)
                .bind(&ip)
                .bind(now)
                .execute(p)
                .await
                .map(drop)
            })?,
        }
        Ok(())
    }

    async fn destroy(&self, id: &str) -> laravel::Result<()> {
        run!(&self.0, |p| sqlx::query("DELETE FROM sessions WHERE id = $1").bind(id).execute(p).await.map(drop))?;
        Ok(())
    }

    async fn destroy_others(&self, user_id: &serde_json::Value, except: &str) -> laravel::Result<()> {
        let Some(user) = user_id.as_i64() else { return Ok(()) };
        run!(&self.0, |p| {
            sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id <> $2")
                .bind(user)
                .bind(except)
                .execute(p)
                .await
                .map(drop)
        })?;
        Ok(())
    }

    async fn collect_garbage(&self, _lifetime: Duration) -> laravel::Result<()> {
        run!(&self.0, |p| {
            sqlx::query("DELETE FROM sessions WHERE expires_at <= $1").bind(now()).execute(p).await.map(drop)
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    async fn db() -> Pool {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        let pool = Pool::Sqlite(pool);
        crate::database::migrate(&pool).await.unwrap();
        pool
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[tokio::test]
    async fn new_existing_and_gone() {
        let s = Sessions(db().await);
        let guest = Identity::default();
        assert_eq!(s.read("a", HOUR).await.unwrap(), None);
        s.write("a", "{\"x\":1}".into(), HOUR, &guest, Write::New).await.unwrap();
        assert_eq!(s.read("a", HOUR).await.unwrap().as_deref(), Some("{\"x\":1}"));
        let public: Option<Vec<u8>> =
            run!(&s.0, |p| { sqlx::query_scalar("SELECT public_id FROM sessions WHERE id = 'a'").fetch_one(p).await })
                .unwrap();
        s.write("a", "{\"x\":2}".into(), HOUR, &guest, Write::Existing).await.unwrap();
        let kept: Option<Vec<u8>> =
            run!(&s.0, |p| { sqlx::query_scalar("SELECT public_id FROM sessions WHERE id = 'a'").fetch_one(p).await })
                .unwrap();
        assert!(public.is_some() && public == kept, "the public id stays");
        assert_eq!(s.read("a", HOUR).await.unwrap().as_deref(), Some("{\"x\":2}"));

        s.destroy("a").await.unwrap();
        s.write("a", "{}".into(), HOUR, &guest, Write::Existing).await.unwrap();
        assert_eq!(s.read("a", HOUR).await.unwrap(), None, "a destroyed session stays destroyed");
    }

    #[tokio::test]
    async fn expired_sessions_are_gone() {
        let s = Sessions(db().await);
        s.write("old", "{}".into(), Duration::ZERO, &Identity::default(), Write::New).await.unwrap();
        assert_eq!(s.read("old", HOUR).await.unwrap(), None);
        s.collect_garbage(HOUR).await.unwrap();
        let n: i64 = run!(&s.0, |p| sqlx::query_scalar("SELECT COUNT(*) FROM sessions").fetch_one(p).await).unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn a_toolkit_row_reads_as_no_session() {
        let s = Sessions(db().await);
        run!(&s.0, |p| {
            sqlx::query("INSERT INTO sessions (id, data, expires_at) VALUES ('t', $1, $2)")
                .bind(vec![0_u8, 159, 146, 150])
                .bind(now() + 60)
                .execute(p)
                .await
                .map(drop)
        })
        .unwrap();
        assert_eq!(s.read("t", HOUR).await.unwrap(), None);
    }
}
