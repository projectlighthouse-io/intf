//! Two-factor sign-in (authenticator codes, backup codes, trusted browsers) and its
//! account settings, on [`identity::two_factor`]. Adapted from the toolkit's `factor2` stubs.

use domain::activity::{Activity, SignInMethod};
use identity::two_factor::{Code, Setup, Status, TRUST_COOKIE, TrustedDevice};
use laravel::{
    auth::{Auth, Authenticated},
    axum::http::{HeaderMap, header},
    cookie::Cookie,
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use serde::Serialize;

use super::{Result, invalid, server_error, to};
use crate::{
    client_ip::{ClientIp, Visitor},
    edge::Intf,
    guard::{AuthUser, Users},
    requests::{
        accounts::Login,
        two_factor::{Challenge, ConfirmCode},
    },
    state::App,
    sudo::RecentlyConfirmed,
};

/// New backup codes, flashed for the next page: stored hashed, so this is the only time
/// they can be shown. No dots: Laravel reads a dot as a path into nested values.
const CODES: &str = "two_factor_backup_codes";

fn failed(e: identity::two_factor::Error) -> laravel::Error {
    use identity::two_factor::Error;
    match e {
        Error::InvalidCode => invalid("code", "That code didn't work. Try the newest one."),
        Error::AlreadyEnabled => invalid("code", "Two-factor is already on."),
        Error::NotEnabled => invalid("code", "Two-factor is off."),
        Error::NoPending => invalid("code", "Sign in again."),
        other => server_error(other),
    }
}

fn trust_days(cx: &App) -> u64 {
    cx.two_factor.settings().trust_for.as_secs() / 86_400
}

/// Whether this browser skips the challenge for `user`.
pub(crate) async fn trusted(cx: &App, user: i64, cookie: Option<&str>) -> Result<bool> {
    match cookie {
        Some(c) => cx.two_factor.check(user, c).await.map_err(failed),
        None => Ok(false),
    }
}

/// Add the trusted-browser cookie to `response`: encrypted by `EncryptCookies`, 30 days,
/// `HttpOnly`, `SameSite=Lax`, `Secure` per `server.secure_cookies`.
pub(crate) fn trust(response: Response, cx: &App, value: String) -> Response {
    let cookie = Cookie::new(TRUST_COOKIE, value)
        .max_age(cx.two_factor.settings().trust_for)
        .http_only(true)
        .same_site(laravel::cookie::SameSite::Lax)
        .secure(cx.cfg.server.secure_cookies)
        .path("/");
    response.with_cookie(cookie)
}

/// The browser's trusted-browser cookie and `User-Agent`.
pub struct Device {
    /// [`TRUST_COOKIE`]'s value: Laravel's (decrypted), or the toolkit's signed one, which
    /// `EncryptCookies` drops and [`crate::legacy_sign_in::Capture`] keeps aside.
    pub cookie: Option<String>,
    /// For the trusted-browsers list.
    pub user_agent: Option<String>,
}

impl<S: Send + Sync> laravel::axum::extract::FromRequestParts<S> for Device {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut laravel::axum::http::request::Parts,
        _: &S,
    ) -> std::result::Result<Self, Self::Rejection> {
        Ok(Self::of(&parts.headers, parts.extensions.get::<crate::legacy_sign_in::LegacyTrust>()))
    }
}

impl Device {
    fn of(headers: &HeaderMap, legacy: Option<&crate::legacy_sign_in::LegacyTrust>) -> Self {
        let cookie = crate::web::cookie(headers, TRUST_COOKIE).or_else(|| legacy.map(|l| l.0.clone()));
        let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(str::to_owned);
        Self { cookie, user_agent }
    }
}

/// `POST /login`: the password, then (two-factor on, browser not trusted) the challenge.
/// Failures are limited per email and IP (`[rate_limits] login`); a success clears the count.
pub async fn login(
    cx: Intf,
    who: Visitor,
    auth: Auth<AuthUser>,
    session: Session,
    device: Device,
    input: Valid<Login>,
) -> Result<Redirect> {
    let key = format!("login:{}|{}", input.email.trim().to_lowercase(), who.ip.0);
    let limiter = &cx.login_limiter;
    let check = limiter.check(&key).await.map_err(server_error)?;
    if !check.allowed {
        return Err(invalid(
            "email",
            format!("Too many attempts. Try again in {} seconds.", check.retry_after.as_secs().max(1)),
        ));
    }
    let Some(user) = crate::guard::validate(&input.email, &input.password).await? else {
        limiter.hit(&key).await.map_err(server_error)?;
        return Err(invalid("email", "These credentials don't match an account."));
    };
    limiter.clear(&key).await.map_err(server_error)?;
    let tf = &cx.two_factor;
    if tf.enabled(user.id).await.map_err(failed)? && !trusted(&cx, user.id, device.cookie.as_deref()).await? {
        tf.begin(&crate::web::WebSession(session), user.id, input.remember);
        return Ok(to("/two-factor"));
    }
    crate::activity::signed_in(&cx, user.id, &who, SignInMethod::Password).await;
    crate::guard::login(&auth, &user, input.remember).await?;
    Ok(to(crate::sudo::intended(&session, "/")))
}

/// Props for `auth/two-factor`.
#[derive(Serialize)]
pub struct ChallengePage {
    trust_days: u64,
}

/// `GET /two-factor`: only after a correct password; otherwise back to login.
pub async fn challenge_page(cx: Intf, session: Session) -> Response {
    match cx.two_factor.pending(&crate::web::WebSession(session)) {
        Some(_) => inertia::render("auth/two-factor", ChallengePage { trust_days: trust_days(&cx) }).into_response(),
        None => to("/login").into_response(),
    }
}

/// `POST /two-factor/challenge`: an app code or a backup code finishes signing in.
/// Wrong codes are limited per user and IP (`[rate_limits] two_factor`).
pub async fn challenge(
    cx: Intf,
    auth: Auth<AuthUser>,
    session: Session,
    device: Device,
    who: Visitor,
    input: Valid<Challenge>,
) -> Result<Response> {
    let tf = &cx.two_factor;
    let web = crate::web::WebSession(session.clone());
    let Some(pending) = tf.pending(&web) else { return Ok(to("/login").into_response()) };
    let code = match (&input.backup_code, &input.code) {
        (Some(backup), _) => Code::Backup(backup),
        (None, code) => Code::Totp(code.as_deref().unwrap_or_default()),
    };
    let field = if input.backup_code.is_some() { "backup_code" } else { "code" };
    let key = format!("two-factor:{}|{}", pending.user_id, who.ip.0);
    let limiter = &cx.two_factor_limiter;
    let check = limiter.check(&key).await.map_err(server_error)?;
    if !check.allowed {
        return Err(invalid(
            field,
            format!("Too many attempts. Try again in {} seconds.", check.retry_after.as_secs().max(1)),
        ));
    }
    let passed = match tf.challenge(&web, code).await {
        Ok(passed) => passed,
        Err(identity::two_factor::Error::NoPending) => return Ok(to("/login").into_response()),
        Err(identity::two_factor::Error::InvalidCode) => {
            limiter.hit(&key).await.map_err(server_error)?;
            return Err(invalid(field, "That code didn't work."));
        }
        Err(e) => return Err(failed(e)),
    };
    limiter.clear(&key).await.map_err(server_error)?;
    let Some(user) = laravel::auth::UserProvider::find(&Users, &passed.user_id).await? else {
        return Ok(to("/login").into_response());
    };
    crate::activity::signed_in(&cx, user.id, &who, SignInMethod::Password).await;
    crate::guard::login(&auth, &user, passed.remember).await?;
    let home = to(crate::sudo::intended(&session, "/")).into_response();
    if input.trust_browser {
        let value = tf.trust(user.id, device.user_agent.as_deref(), Some(who.ip.0)).await.map_err(failed)?;
        return Ok(trust(home, &cx, value));
    }
    Ok(home)
}

/// Props for `account/two-factor` (page built in floor 6).
#[derive(Serialize)]
pub struct SettingsPage {
    status: Status,
    /// While setting up: the QR code and secret for the authenticator app.
    setup: Option<Setup>,
    /// Right after turning on or regenerating; never again.
    backup_codes: Option<Vec<String>>,
    /// Browsers that skip the code.
    devices: Vec<TrustedDevice>,
}

/// `GET /account/two-factor`.
pub async fn show(cx: Intf, Authenticated(user): Authenticated<AuthUser>, session: Session) -> Result<inertia::Page> {
    let tf = &cx.two_factor;
    let status = tf.status(user.id).await.map_err(failed)?;
    let setup = if status.confirming { Some(tf.setup(user.id, &user.email).await.map_err(failed)?) } else { None };
    let devices = tf.devices(user.id).await.map_err(failed)?;
    let backup_codes = session.get(CODES);
    Ok(inertia::render("account/two-factor", SettingsPage { status, setup, backup_codes, devices }))
}

/// `POST /account/two-factor`: start setting up. Sudo mode: someone with a stolen session
/// could otherwise add their own authenticator and lock the owner out.
pub async fn enable(cx: Intf, RecentlyConfirmed(user): RecentlyConfirmed) -> Result<Redirect> {
    cx.two_factor.setup(user.id, &user.email).await.map_err(failed)?;
    Ok(to("/account/two-factor"))
}

/// `POST /account/two-factor/confirm`: the first code turns it on and shows backup codes.
pub async fn confirm(
    cx: Intf,
    ip: ClientIp,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
    input: Valid<ConfirmCode>,
) -> Result<Redirect> {
    let codes = cx.two_factor.confirm(user.id, &input.code).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::TwoFactorEnabled).await;
    session.flash(CODES, &codes);
    Ok(to("/account/two-factor"))
}

/// `DELETE /account/two-factor`: turn it off. Sudo mode.
pub async fn disable(cx: Intf, ip: ClientIp, RecentlyConfirmed(user): RecentlyConfirmed) -> Result<Response> {
    cx.two_factor.disable(user.id).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::TwoFactorDisabled).await;
    Ok(to("/account/two-factor").into_response().without_cookie(TRUST_COOKIE))
}

/// `POST /account/two-factor/backup-codes`: new codes; the old ones stop working. Sudo mode.
pub async fn regenerate(cx: Intf, RecentlyConfirmed(user): RecentlyConfirmed, session: Session) -> Result<Redirect> {
    let codes = cx.two_factor.regenerate_backup_codes(user.id).await.map_err(failed)?;
    session.flash(CODES, &codes);
    Ok(to("/account/two-factor"))
}

/// `DELETE /account/two-factor/devices/{device}`: stop trusting a browser.
pub async fn forget_device(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    Params(device): Params<uuid::Uuid>,
) -> Result<Redirect> {
    match cx.two_factor.revoke(user.id, device).await.map_err(failed)? {
        true => Ok(to("/account/two-factor")),
        false => Err(super::not_found()),
    }
}
