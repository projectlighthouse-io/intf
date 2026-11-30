//! Two-factor sign-in (authenticator codes, backup codes, trusted browsers) and its
//! account settings. Adapted from the toolkit's `factor2` stubs.

use auth::{AttemptError, Auth, Authed, Provider, RecentlyConfirmed};
use domain::activity::{Activity, SignInMethod};
use factor2::{ChallengeError, Code, Device, Setup, Status, TrustedDevice, Uuid};
use route::{
    Body, Cx, IntoResponse, Json, Path, Redirect,
    http::{HeaderValue, Response, StatusCode, header},
};
use serde::Serialize;
use session::Session;
use validate::Valid;

use super::{invalid, server_error};
use crate::{
    client_ip::ClientIp,
    requests::{
        accounts::Login,
        two_factor::{Challenge, ConfirmCode},
    },
    state::App,
    users::{User, UserStore},
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// New backup codes, flashed for the next page: stored hashed, so this is the only time
/// they can be shown.
const CODES: &str = "two_factor.backup_codes";

fn failed(e: factor2::Error) -> Response<Body> {
    match e {
        factor2::Error::InvalidCode => invalid("code", "That code didn't work. Try the newest one."),
        factor2::Error::AlreadyEnabled => invalid("code", "Two-factor is already on."),
        factor2::Error::NotEnabled => invalid("code", "Two-factor is off."),
        factor2::Error::Other(e) => server_error(e),
    }
}

fn with_cookie(redirect: Redirect, cookie: &str) -> Result<Response<Body>> {
    let mut res = redirect.into_response();
    res.headers_mut().append(header::SET_COOKIE, HeaderValue::from_str(cookie).map_err(server_error)?);
    Ok(res)
}

fn trust_days(cx: &App) -> u64 {
    cx.two_factor.settings().trust_for.as_secs() / 86_400
}

/// `POST /login`: the password, then (two-factor on, browser not trusted) the challenge.
/// The auth layer throttles failures per email and IP (`[rate_limits] login`).
pub async fn login(
    cx: Cx<App>,
    ip: ClientIp,
    auth: Auth<User>,
    session: Session,
    device: Device,
    input: Valid<Json<Login>>,
) -> Result<Redirect> {
    let users = UserStore { pool: cx.pool.clone() };
    let user = match auth.validate(&users, input.email.trim(), &input.password).await {
        Ok(user) => user,
        Err(AttemptError::Failed) => return Err(invalid("email", "These credentials don't match an account.")),
        Err(AttemptError::Throttled(wait)) => {
            return Err(invalid(
                "email",
                format!("Too many attempts. Try again in {} seconds.", wait.as_secs().max(1)),
            ));
        }
        Err(AttemptError::Other(e)) => return Err(server_error(e)),
    };
    let tf = &cx.two_factor;
    if tf.enabled(user.id).await.map_err(failed)? && !tf.trusted(user.id, &device).await.map_err(failed)? {
        tf.begin(&session, user.id, input.remember).map_err(failed)?;
        return Ok(Redirect::to_route("two-factor.login"));
    }
    crate::activity::account(&cx, user.id, Some(ip), Activity::SignedIn { method: SignInMethod::Password }).await;
    if input.remember {
        auth.login_remember(&user);
    } else {
        auth.login(&user);
    }
    Ok(Redirect::to(auth.intended("/")))
}

/// Props for `auth/two-factor`.
#[derive(Serialize)]
pub struct ChallengePage {
    trust_days: u64,
}

/// `GET /two-factor`: only after a correct password; otherwise back to login.
pub async fn challenge_page(
    cx: Cx<App>,
    session: Session,
) -> std::result::Result<inertia::Page<ChallengePage>, Redirect> {
    match cx.two_factor.pending(&session) {
        Some(_) => Ok(inertia::render("auth/two-factor", ChallengePage { trust_days: trust_days(&cx) })),
        None => Err(Redirect::to_route("login")),
    }
}

/// `POST /two-factor/challenge`: an app code or a backup code finishes signing in.
/// Wrong codes are throttled per user and IP (`[rate_limits] two_factor`).
pub async fn challenge(
    cx: Cx<App>,
    auth: Auth<User>,
    session: Session,
    device: Device,
    ip: ClientIp,
    input: Valid<Json<Challenge>>,
) -> Result<Response<Body>> {
    let tf = &cx.two_factor;
    let code = match (&input.backup_code, &input.code) {
        (Some(backup), _) => Code::Backup(backup),
        (None, code) => Code::Totp(code.as_deref().unwrap_or_default()),
    };
    let field = if input.backup_code.is_some() { "backup_code" } else { "code" };
    let ip_addr = ip;
    let ip = Some(ip.0);
    let passed = match tf.challenge(&session, ip, code).await {
        Ok(passed) => passed,
        Err(ChallengeError::NoPending) => return Ok(Redirect::to_route("login").into_response()),
        Err(ChallengeError::Throttled(wait)) => {
            return Err(invalid(field, format!("Too many attempts. Try again in {} seconds.", wait.as_secs().max(1))));
        }
        Err(ChallengeError::InvalidCode { .. }) => return Err(invalid(field, "That code didn't work.")),
        Err(ChallengeError::Other(e)) => return Err(failed(e)),
    };
    let users = UserStore { pool: cx.pool.clone() };
    let Some(user) = users.find(passed.user_id).await.map_err(server_error)? else {
        return Ok(Redirect::to_route("login").into_response());
    };
    crate::activity::account(&cx, user.id, Some(ip_addr), Activity::SignedIn { method: SignInMethod::Password }).await;
    if passed.remember {
        auth.login_remember(&user);
    } else {
        auth.login(&user);
    }
    let home = Redirect::to(auth.intended("/"));
    if input.trust_browser {
        with_cookie(home, &tf.trust(user.id, &device, ip).await.map_err(failed)?)
    } else {
        Ok(home.into_response())
    }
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
pub async fn show(cx: Cx<App>, user: Authed<User>, session: Session) -> Result<inertia::Page<SettingsPage>> {
    let tf = &cx.two_factor;
    let status = tf.status(user.id).await.map_err(failed)?;
    let setup = if status.confirming { Some(tf.setup(user.id, &user.email).await.map_err(failed)?) } else { None };
    let devices = tf.devices(user.id).await.map_err(failed)?;
    let backup_codes = session.get(CODES).ok().flatten();
    Ok(inertia::render("account/two-factor", SettingsPage { status, setup, backup_codes, devices }))
}

/// `POST /account/two-factor`: start setting up. Sudo mode: someone with a stolen session
/// could otherwise add their own authenticator and lock the owner out.
pub async fn enable(cx: Cx<App>, user: RecentlyConfirmed<User>) -> Result<Redirect> {
    cx.two_factor.setup(user.id, &user.email).await.map_err(failed)?;
    Ok(Redirect::to_route("two-factor.show"))
}

/// `POST /account/two-factor/confirm`: the first code turns it on and shows backup codes.
pub async fn confirm(
    cx: Cx<App>,
    ip: ClientIp,
    user: Authed<User>,
    session: Session,
    input: Valid<Json<ConfirmCode>>,
) -> Result<Redirect> {
    let codes = cx.two_factor.confirm(user.id, &input.code).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::TwoFactorEnabled).await;
    if let Err(e) = session.flash(CODES, &codes) {
        tracing::error!(error = %e, "flashing backup codes");
    }
    Ok(Redirect::to_route("two-factor.show"))
}

/// `DELETE /account/two-factor`: turn it off. Sudo mode.
pub async fn disable(cx: Cx<App>, ip: ClientIp, user: RecentlyConfirmed<User>) -> Result<Response<Body>> {
    cx.two_factor.disable(user.id).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::TwoFactorDisabled).await;
    with_cookie(Redirect::to_route("two-factor.show"), &cx.two_factor.forget_cookie())
}

/// `POST /account/two-factor/backup-codes`: new codes; the old ones stop working. Sudo mode.
pub async fn regenerate(cx: Cx<App>, user: RecentlyConfirmed<User>, session: Session) -> Result<Redirect> {
    let codes = cx.two_factor.regenerate_backup_codes(user.id).await.map_err(failed)?;
    if let Err(e) = session.flash(CODES, &codes) {
        tracing::error!(error = %e, "flashing backup codes");
    }
    Ok(Redirect::to_route("two-factor.show"))
}

/// `DELETE /account/two-factor/devices/{device}`: stop trusting a browser.
pub async fn forget_device(
    cx: Cx<App>,
    user: Authed<User>,
    Path(device): Path<Uuid<TrustedDevice>>,
) -> Result<Redirect> {
    match cx.two_factor.revoke(user.id, device).await.map_err(failed)? {
        true => Ok(Redirect::to_route("two-factor.show")),
        false => Err(StatusCode::NOT_FOUND.into_response()),
    }
}
