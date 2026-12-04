//! Laravel's `web` group as intf runs it: cookies, the session in Laravel's `sessions` table
//! (its `database` driver), CSRF, the one-time carry-over of toolkit sign-ins, and Inertia.
//!
//! Order (outermost first):
//! 0. The client IP through trusted proxies ([`crate::client_ip::tag`]) and our security headers
//!    ([`crate::edge::Headers`]).
//! 1. [`XsrfHeader`]: accept `X-XSRF-TOKEN` as sent percent-encoded (see below).
//! 2. [`crate::legacy_sign_in::Capture`]: read the toolkit's cookies before EncryptCookies
//!    drops them (they don't decrypt as Laravel's).
//! 3. `EncryptCookies`, `StartSession`.
//! 4. [`crate::legacy_sign_in::SignIn`]: sign in whoever the toolkit's cookies named.
//! 5. [`crate::sessions::PublicId`]: the session's browser list id.
//! 6. `PreventRequestForgery`: 419 without the session's token.
//! 7. Inertia ([`crate::pages::Pages`]).
//!
//! Cookies: the session cookie is `[session] cookie_name`, the CSRF cookie `XSRF-TOKEN`, and
//! "remember me" Laravel's `remember_web` (not configurable). Laravel encrypts each cookie's
//! value (its encrypter, with a MAC of the cookie name inside) and percent-encodes the result in
//! `Set-Cookie`, so `XSRF-TOKEN`'s value is base64 with `%2B`, `%2F` and `%3D` in it. Browsers'
//! Inertia/axios decode it before sending `X-XSRF-TOKEN`; a client that echoes the raw cookie
//! (our tests) doesn't. [`XsrfHeader`] decodes the header so both work.

use laravel::{
    config::Config as LaravelConfig,
    cookie::EncryptCookies,
    http::{Middleware, MiddlewareGroup, Next, Request, Response, middleware::PreventRequestForgery},
    session::{Session, StartSession},
};

use crate::config::Config;

/// The session settings from `[session]` and `server.secure_cookies`, for Laravel's config.
#[derive(Clone, Debug)]
pub struct SessionSettings {
    cookie: String,
    lifetime: std::time::Duration,
    same_site: crate::config::SameSite,
    secure: bool,
}

impl SessionSettings {
    /// From our config.
    pub fn new(cfg: &Config) -> Self {
        Self {
            cookie: cfg.session.cookie_name.clone(),
            lifetime: cfg.session.lifetime,
            same_site: cfg.session.same_site,
            secure: cfg.server.secure_cookies,
        }
    }

    /// Set Laravel's `session` section: the `database` driver on the default connection's
    /// `sessions` table, unencrypted (the browser list reads the payload's public id), cookie
    /// name, lifetime (exact, not rounded to minutes as `SESSION_LIFETIME` would), SameSite and
    /// Secure.
    pub fn apply(&self, config: &mut LaravelConfig) {
        let session = &mut config.session;
        session.driver = laravel::config::session::Driver::Database;
        session.connection = None;
        "sessions".clone_into(&mut session.table);
        session.encrypt = false;
        session.cookie.clone_from(&self.cookie);
        session.lifetime = self.lifetime.into();
        session.same_site = self.same_site.into();
        session.secure = Some(self.secure);
        session.http_only = true;
        session.expire_on_close = false;
    }
}

/// The `web` group, replacing Laravel's default (see the module docs for the order).
pub fn group(
    web: &mut MiddlewareGroup,
    edge: (std::sync::Arc<[ipnet::IpNet]>, crate::edge::Headers),
    legacy: crate::legacy_sign_in::Capture,
    pages: crate::pages::Pages,
) {
    let (trusted, headers) = edge;
    let tag = tower::util::MapRequestLayer::new(move |req| crate::client_ip::tag(req, &trusted));
    *web = MiddlewareGroup::new()
        .with(laravel::http::layer(tag))
        .with(headers)
        .with(XsrfHeader)
        .with(legacy)
        .with(EncryptCookies::default())
        .with(StartSession)
        .with(crate::legacy_sign_in::SignIn)
        .with(crate::sessions::PublicId)
        .with(PreventRequestForgery::new())
        .with(laravel::inertia::middleware(pages));
}

/// Sends a signed-in visitor home (`303` to `/`): for pages only guests need, such as the
/// login page. Laravel's `RedirectIfAuthenticated` would send an absolute URL.
#[derive(Debug, Clone, Copy, Default)]
pub struct RedirectIfSignedIn;

impl Middleware for RedirectIfSignedIn {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if request.user::<crate::guard::AuthUser>().await?.is_some() {
            return Ok(laravel::http::IntoResponse::into_response(see_other("/")));
        }
        Ok(next.run(request).await)
    }
}

/// A cookie's value as the browser sent it, after `EncryptCookies` (decrypted, then
/// percent-encoded again by it). `None` when absent or it didn't decrypt.
pub fn cookie(headers: &laravel::axum::http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(laravel::axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .and_then(|(_, v)| percent_decode(v))
}

/// Percent-decodes `X-XSRF-TOKEN`, so a client that sends the `XSRF-TOKEN` cookie exactly as
/// `Set-Cookie` wrote it passes CSRF like a browser that decoded it first. Laravel's encrypted
/// values are base64 and never contain `%`, so decoding a decoded value changes nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct XsrfHeader;

impl Middleware for XsrfHeader {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let decoded = request.header("x-xsrf-token").filter(|v| v.contains('%')).and_then(percent_decode);
        if let Some(value) = decoded.and_then(|v| laravel::axum::http::HeaderValue::from_str(&v).ok()) {
            request.headers_mut().insert("x-xsrf-token", value);
        }
        Ok(next.run(request).await)
    }
}

/// `%XX` escapes to bytes; `None` for a malformed escape or a result that isn't UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Laravel's session as [`identity::SessionData`], so `identity::{teams, two_factor, passkeys}`
/// run on it. Keys are plain (no dots): Laravel reads a dot as a path into nested values.
#[derive(Clone)]
pub struct WebSession(pub Session);

impl identity::SessionData for WebSession {
    fn get(&self, key: &str) -> Option<serde_json::Value> {
        self.0.get(key)
    }

    fn put(&self, key: &str, value: serde_json::Value) {
        self.0.put(key, value);
    }

    fn take(&self, key: &str) -> Option<serde_json::Value> {
        self.0.pull(key)
    }
}

impl<S: Send + Sync> laravel::axum::extract::FromRequestParts<S> for WebSession {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut laravel::axum::http::request::Parts, state: &S) -> laravel::Result<Self> {
        Session::from_request_parts(parts, state).await.map(Self)
    }
}

/// Whether a request wants a JSON answer rather than a page: it accepts `application/json` and
/// isn't an Inertia visit (those follow redirects like pages). The toolkit's rule, kept.
pub fn wants_json(headers: &laravel::axum::http::HeaderMap) -> bool {
    let accept = headers.get(laravel::axum::http::header::ACCEPT).and_then(|v| v.to_str().ok());
    identity::teams::wants_json(accept, headers.contains_key("x-inertia"))
}

/// A `303 See Other` to `to`: a page redirect that a browser (and Inertia) follows with a `GET`.
pub fn see_other(to: &str) -> laravel::axum::response::Response {
    use laravel::axum::{http::StatusCode, response::IntoResponse};
    (StatusCode::SEE_OTHER, [(laravel::axum::http::header::LOCATION, to.to_owned())]).into_response()
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(super::percent_decode("eyJ%2B%2F%3D%3D").as_deref(), Some("eyJ+/=="));
        assert_eq!(super::percent_decode("plain").as_deref(), Some("plain"));
        assert_eq!(super::percent_decode("bad%2"), None);
        assert_eq!(super::percent_decode("bad%zz"), None);
    }
}
