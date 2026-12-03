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

/// The session key holding the row's `public_id` (a UUID string), so it survives Laravel giving
/// the session a new id at sign-in. Read it to name the current browser in the browser list.
pub const PUBLIC_ID: &str = "_public_id";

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
        let row: Option<(Vec<u8>, Option<domain::ids::StoredUuid>)> = run!(&self.0, |p| {
            sqlx::query_as("SELECT data, public_id FROM sessions WHERE id = $1 AND expires_at > $2")
                .bind(id)
                .bind(now())
                .fetch_optional(p)
                .await
        })?;
        let Some((data, public_id)) = row else { return Ok(None) };
        // A row the toolkit wrote isn't Laravel's payload: start over (the cookie fallback
        // carries the sign-in across; see `legacy_sign_in`).
        let Ok(serde_json::Value::Object(mut attributes)) = serde_json::from_slice::<serde_json::Value>(&data) else {
            return Ok(None);
        };
        if attributes.get("data").is_some_and(serde_json::Value::is_object) && attributes.contains_key("flash") {
            return Ok(None);
        }
        // The row's public id rides in the session, so a new id (sign-in) keeps it.
        if let Some(public_id) = public_id {
            attributes.entry(PUBLIC_ID).or_insert_with(|| public_id.to_string().into());
        }
        Ok(Some(serde_json::Value::Object(attributes).to_string()))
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
        // A session that was read keeps its row's public id across a new session id.
        let public_id = serde_json::from_str::<serde_json::Value>(&payload)
            .ok()
            .and_then(|v| v.get(PUBLIC_ID)?.as_str()?.parse::<uuid::Uuid>().ok())
            .unwrap_or_else(uuid::Uuid::now_v7);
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
                .bind(domain::ids::StoredUuid(public_id))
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

    async fn read(s: &Sessions, id: &str) -> serde_json::Value {
        serde_json::from_str(&s.read(id, HOUR).await.unwrap().expect("a session")).unwrap()
    }

    async fn public_id(s: &Sessions, id: &str) -> uuid::Uuid {
        let stored: domain::ids::StoredUuid = run!(&s.0, |p| {
            sqlx::query_scalar("SELECT public_id FROM sessions WHERE id = $1").bind(id).fetch_one(p).await
        })
        .unwrap();
        stored.0
    }

    #[tokio::test]
    async fn a_new_session_id_keeps_the_public_id() {
        let s = Sessions(db().await);
        let guest = Identity::default();
        s.write("old", "{}".into(), HOUR, &guest, Write::New).await.unwrap();
        let public = public_id(&s, "old").await;
        // Laravel regenerates at sign-in: the old row goes, the attributes it read are written new.
        let attributes = s.read("old", HOUR).await.unwrap().unwrap();
        s.destroy("old").await.unwrap();
        s.write("new", attributes, HOUR, &guest, Write::New).await.unwrap();
        assert_eq!(public_id(&s, "new").await, public);
    }

    #[tokio::test]
    async fn a_toolkit_json_row_reads_as_no_session() {
        let s = Sessions(db().await);
        run!(&s.0, |p| {
            sqlx::query("INSERT INTO sessions (id, data, expires_at) VALUES ('t', $1, $2)")
                .bind(br#"{"data":{"_auth_id":42,"_token":"t"},"flash":[],"user_id":42}"#.to_vec())
                .bind(now() + 60)
                .execute(p)
                .await
                .map(drop)
        })
        .unwrap();
        assert_eq!(s.read("t", HOUR).await.unwrap(), None);
    }

    #[tokio::test]
    async fn new_existing_and_gone() {
        let s = Sessions(db().await);
        let guest = Identity::default();
        assert_eq!(s.read("a", HOUR).await.unwrap(), None);
        s.write("a", "{\"x\":1}".into(), HOUR, &guest, Write::New).await.unwrap();
        assert_eq!(read(&s, "a").await["x"], 1);
        let public = public_id(&s, "a").await;
        s.write("a", "{\"x\":2}".into(), HOUR, &guest, Write::Existing).await.unwrap();
        assert_eq!(public_id(&s, "a").await, public, "the public id stays");
        let read = read(&s, "a").await;
        assert_eq!(read["x"], 2);
        assert_eq!(read[PUBLIC_ID], public.to_string(), "the session knows its public id");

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
