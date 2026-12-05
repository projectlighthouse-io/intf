//! One-time carry-over of toolkit sign-ins, so nobody is signed out by the switch to Laravel.
//!
//! [`Capture`] runs before `EncryptCookies`, which would drop the toolkit's cookies (they don't
//! decrypt as Laravel's). It takes:
//! - the toolkit session cookie (`[session] cookie_name`, the same name Laravel's session cookie
//!   now has): `securecookie`-encrypted session id, opened with [`identity::legacy::Keys::decrypt`];
//! - the toolkit "remember me" cookie `remember`: signed `(user id, token)`, 400 days, read with
//!   [`identity::legacy::Keys::remember`].
//!
//! [`SignIn`] runs after `StartSession`. With nobody signed in: the toolkit session's row (in
//! Laravel's `sessions` table since migration `20261204000100`, its JSON in `payload`) gives the
//! user ([`identity::legacy::session_user`]); they're signed in with Laravel (a new session id;
//! the row's browser list id, [`crate::sessions::PUBLIC_ID`], carried over) and the old row is
//! deleted. Failing that, a remember
//! cookie whose token matches `users.remember_token` (compared in constant time) signs the user
//! in with Laravel's remember cookie. The old `remember` cookie is expired either way; the
//! session cookie is replaced by Laravel's own.

use std::{sync::Arc, time::Duration};

use laravel::{
    auth::{Auth, UserProvider},
    axum::http::{HeaderValue, header},
    http::{Middleware, Next, Request, Response},
};

use crate::{
    guard::{AuthUser, Users},
    models::SessionRow,
    sessions::PUBLIC_ID,
};

/// The toolkit's remember cookie.
pub const REMEMBER_COOKIE: &str = "remember";
/// How long the toolkit's remember cookie lasted.
const REMEMBER_FOR: Duration = Duration::from_secs(400 * 86_400);

/// The `two_factor_trusted` cookie as the browser sent it, before `EncryptCookies` drops a
/// value the toolkit signed (it isn't Laravel's encryption). Two-factor reads it when the
/// decrypted cookie is missing; a value that is neither format passes nothing.
#[derive(Clone, Debug)]
pub struct LegacyTrust(pub String);

/// What the toolkit's cookies said, for [`SignIn`].
#[derive(Clone, Debug, Default)]
struct Legacy {
    /// The toolkit session id.
    session: Option<String>,
    /// The remember cookie's user id and token.
    remember: Option<(i64, String)>,
}

/// Takes the toolkit's cookies off the request (see the module docs).
#[derive(Clone)]
pub struct Capture {
    cookie: String,
    lifetime: Duration,
    keys: Arc<identity::legacy::Keys>,
}

impl Capture {
    /// For our config: the session cookie's name and lifetime, and `APP_KEY`.
    ///
    /// # Errors
    /// An `APP_KEY` that isn't a list of 32-byte keys (checked at config load already).
    pub fn new(cfg: &crate::config::Config) -> Result<Self, crate::error::AppError> {
        use crate::config::ExposeSecret;
        let keys = identity::legacy::Keys::parse(cfg.crypt.app_key.expose_secret())
            .ok_or_else(|| crate::error::AppError::Config("crypt.app_key: not a list of 32-byte keys".into()))?;
        Ok(Self { cookie: cfg.session.cookie_name.clone(), lifetime: cfg.session.lifetime, keys: Arc::new(keys) })
    }
}

impl Middleware for Capture {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let mut legacy = Legacy::default();
        let mut had_remember = false;
        let mut kept = Vec::new();
        let mut trust = None;
        for pair in request
            .headers()
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            if name == identity::two_factor::TRUST_COOKIE && !value.contains('%') {
                trust = Some(LegacyTrust(value.to_owned()));
            }
            if name == REMEMBER_COOKIE {
                had_remember = true;
                legacy.remember = self.keys.remember(value, REMEMBER_FOR);
                continue;
            }
            if name == self.cookie
                && let Some(id) = self.keys.decrypt::<String>(name, value, self.lifetime)
            {
                legacy.session = Some(id);
                continue;
            }
            kept.push(pair.to_owned());
        }
        if let Some(trust) = trust {
            request.extensions_mut().insert(trust);
        }
        if legacy.session.is_none() && !had_remember {
            return Ok(next.run(request).await);
        }
        let headers = request.headers_mut();
        headers.remove(header::COOKIE);
        if let Ok(value) = HeaderValue::from_str(&kept.join("; "))
            && !kept.is_empty()
        {
            headers.insert(header::COOKIE, value);
        }
        request.extensions_mut().insert(legacy);
        let mut response = next.run(request).await;
        if had_remember {
            response
                .headers_mut()
                .append(header::SET_COOKIE, HeaderValue::from_static("remember=; Path=/; Max-Age=0; HttpOnly"));
        }
        Ok(response)
    }
}

/// Signs in whoever the toolkit's cookies named (see the module docs). After `StartSession`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignIn;

impl Middleware for SignIn {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(legacy) = request.extension::<Legacy>().cloned() else {
            return Ok(next.run(request).await);
        };
        let (parts, body) = request.into_http().into_parts();
        let auth = Auth::<AuthUser>::of(&parts).await?;
        if auth.user().await?.is_none() {
            let session = parts.extensions.get::<laravel::session::Session>().cloned();
            let mut signed_in = false;
            if let (Some(id), Some(session)) = (&legacy.session, &session) {
                signed_in = from_session(&auth, session, id).await?;
            }
            if !signed_in && let Some((id, token)) = &legacy.remember {
                from_remember(&auth, *id, token).await?;
            }
        }
        Ok(next.run(Request::from_http(laravel::axum::http::Request::from_parts(parts, body))).await)
    }
}

/// Sign in the user of the toolkit session `id` if it hasn't expired (Laravel's rule: active
/// within the session lifetime), and delete its row. Whether someone was.
async fn from_session(auth: &Auth<AuthUser>, session: &laravel::session::Session, id: &str) -> laravel::Result<bool> {
    let lifetime = *laravel::config().session.lifetime;
    let idle_since = laravel::time::Timestamp::now().checked_sub(lifetime).unwrap_or(laravel::time::Timestamp::MIN);
    let row =
        SessionRow::query().filter(SessionRow::id.eq(id) & SessionRow::last_activity.ge(idle_since)).first().await?;
    let Some(row) = row else { return Ok(false) };
    let user = match identity::legacy::session_user(row.payload.as_bytes()) {
        Some(user_id) => Users.find(&user_id).await?,
        None => None,
    };
    if let Some(user) = &user {
        let public_id = serde_json::from_str::<serde_json::Value>(&row.payload)
            .ok()
            .and_then(|stored| stored.get(PUBLIC_ID)?.as_str().map(str::to_owned));
        if let Some(public_id) = public_id {
            session.put(PUBLIC_ID, public_id);
        }
        crate::guard::login(auth, user, false).await?;
    }
    SessionRow::query().filter(SessionRow::id.eq(id)).delete().await?;
    Ok(user.is_some())
}

/// Sign in user `id` with Laravel's remember cookie if `token` is their remember token.
async fn from_remember(auth: &Auth<AuthUser>, id: i64, token: &str) -> laravel::Result<()> {
    let Some(user) = Users.find(&id).await? else { return Ok(()) };
    let matches =
        user.remember_token.as_deref().is_some_and(|stored| constant_time_eq(stored.as_bytes(), token.as_bytes()));
    if matches {
        crate::guard::login(auth, &user, true).await?;
    }
    Ok(())
}

/// Equal bytes, in time that depends only on the lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares_tokens() {
        assert!(super::constant_time_eq(b"abc", b"abc"));
        assert!(!super::constant_time_eq(b"abc", b"abd"));
        assert!(!super::constant_time_eq(b"abc", b"abcd"));
    }
}
