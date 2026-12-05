//! Sudo mode: some changes (password, two-factor, passkeys, sessions) need the password
//! confirmed in the last 15 minutes. Laravel for Rust has no password confirmation, so this is
//! intf's, on the Laravel session, with the toolkit's behaviour and session keys:
//!
//! - [`RecentlyConfirmed`] (an extractor) or [`RequireConfirmedPassword`] (route middleware)
//!   lets a signed-in user through if they confirmed recently. Otherwise a page visit gets
//!   `303` to [`CONFIRM_PATH`] and a JSON client `423 Locked`; a guest gets the guard's answer.
//! - The page to return to is remembered: a `GET`'s own path and query, or for a form
//!   submission its same-origin `Referer`. [`intended`] takes it, once.
//! - [`mark_confirmed`] stamps the session after a password (or passkey) check.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use laravel::{
    auth::Authenticated,
    axum::{
        extract::FromRequestParts,
        http::{HeaderMap, Method, StatusCode, Uri, header, request::Parts},
        response::{IntoResponse, Response},
    },
    http::{Middleware, Next, Request},
    session::Session,
};

use crate::guard::AuthUser;

/// When the password was last confirmed (unix seconds).
pub const CONFIRMED_AT: &str = "_auth_password_confirmed_at";
/// Where to go once confirmed.
pub const INTENDED: &str = "_auth_intended";
/// The confirm-password page.
pub const CONFIRM_PATH: &str = "/account/confirm-password";
/// How long a confirmation lasts.
pub const TIMEOUT: Duration = Duration::from_secs(15 * 60);

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Stamp the session: the signed-in user just proved it's them (password or passkey).
pub fn mark_confirmed(session: &Session) {
    session.put(CONFIRMED_AT, now());
}

/// Whether the session's user confirmed within [`TIMEOUT`].
pub fn recently_confirmed(session: &Session) -> bool {
    let timeout = i64::try_from(TIMEOUT.as_secs()).unwrap_or(i64::MAX);
    session.get::<i64>(CONFIRMED_AT).is_some_and(|at| now().saturating_sub(at) < timeout)
}

/// The page sudo mode sent the user away from, or `default`. Taken: the next call gives
/// `default`.
pub fn intended(session: &Session, default: &str) -> String {
    session.pull::<String>(INTENDED).unwrap_or_else(|| default.to_owned())
}

/// The signed-in user, who confirmed their password within [`TIMEOUT`]. See the module docs
/// for what everyone else gets.
#[derive(Clone, Debug)]
pub struct RecentlyConfirmed(pub AuthUser);

impl std::ops::Deref for RecentlyConfirmed {
    type Target = AuthUser;

    fn deref(&self) -> &AuthUser {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for RecentlyConfirmed {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let Authenticated(user) =
            Authenticated::<AuthUser>::from_request_parts(parts, state).await.map_err(IntoResponse::into_response)?;
        let session = Session::from_request_parts(parts, state).await.map_err(IntoResponse::into_response)?;
        match turn_away(&session, &parts.method, &parts.uri, &parts.headers) {
            Some(response) => Err(response),
            None => Ok(Self(user)),
        }
    }
}

/// [`RecentlyConfirmed`] as route middleware, for routes whose handlers don't take it.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequireConfirmedPassword;

impl Middleware for RequireConfirmedPassword {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<laravel::http::Response> {
        let (mut parts, body) = request.into_http().into_parts();
        // A guest gets the guard's answer (the login page, or 401).
        Authenticated::<AuthUser>::from_request_parts(&mut parts, &()).await?;
        let session = parts.extensions.get::<Session>().cloned().ok_or_else(missing_session)?;
        if let Some(response) = turn_away(&session, &parts.method, &parts.uri, &parts.headers) {
            return Ok(laravel::http::IntoResponse::into_response(response));
        }
        let request = Request::from_http(laravel::axum::http::Request::from_parts(parts, body));
        Ok(next.run(request).await)
    }
}

fn missing_session() -> laravel::Error {
    laravel::Error::new(500, MissingSession)
}

#[derive(Debug, thiserror::Error)]
#[error("sudo mode needs the session: put the route in the `web` group")]
struct MissingSession;

/// `None` when confirmed recently; else remember where to return, and the answer that says
/// where to go.
fn turn_away(session: &Session, method: &Method, uri: &Uri, headers: &HeaderMap) -> Option<Response> {
    if recently_confirmed(session) {
        return None;
    }
    if let Some(path) = intended_path(method, uri, headers) {
        session.put(INTENDED, path);
    }
    Some(if crate::web::wants_json(headers) {
        StatusCode::LOCKED.into_response()
    } else {
        crate::web::see_other(CONFIRM_PATH)
    })
}

/// Where to return after confirming: a `GET`'s own path, or for a form submission the page it
/// came from (the `Referer`, when it's on this host).
fn intended_path(method: &Method, uri: &Uri, headers: &HeaderMap) -> Option<String> {
    if method == Method::GET {
        return Some(uri.path_and_query().map_or("/", |p| p.as_str()).to_owned());
    }
    let referer = headers.get(header::REFERER)?.to_str().ok()?;
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let rest = referer.split_once("://")?.1;
    let (origin, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    (origin == host && path.starts_with('/') && !path.starts_with("//")).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use laravel::axum::http::{HeaderMap, HeaderValue, Method, Uri, header};

    use super::intended_path;

    fn headers(referer: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("panel.test"));
        h.insert(header::REFERER, HeaderValue::from_str(referer).unwrap_or(HeaderValue::from_static("")));
        h
    }

    #[test]
    fn remembers_get_paths_and_same_origin_referers() {
        let uri: Uri = "/account/password?tab=1".parse().unwrap_or_default();
        assert_eq!(intended_path(&Method::GET, &uri, &HeaderMap::new()).as_deref(), Some("/account/password?tab=1"));
        let post: Uri = "/account/two-factor".parse().unwrap_or_default();
        assert_eq!(
            intended_path(&Method::POST, &post, &headers("https://panel.test/account/security")).as_deref(),
            Some("/account/security")
        );
        assert_eq!(intended_path(&Method::POST, &post, &headers("https://evil.test/x")), None);
        assert_eq!(intended_path(&Method::POST, &post, &headers("https://panel.test//evil.test/x")), None);
        assert_eq!(intended_path(&Method::DELETE, &post, &HeaderMap::new()), None);
    }
}
