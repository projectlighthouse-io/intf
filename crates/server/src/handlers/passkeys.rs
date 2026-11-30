//! Passkeys: passwordless sign-in, a passkey as the second factor, sudo mode with a
//! passkey, and managing them on the account. Adapted from the toolkit's `passkeys` stubs.
//!
//! Each ceremony is two requests: `*_options` answers the JSON options for
//! `navigator.credentials.create/get` (keeping the challenge in the session), then the
//! browser posts `credential.toJSON()` back.

use auth::{Auth, Authed, Provider, RecentlyConfirmed};
use domain::activity::{Activity, SignInMethod};
use factor2::Device;
use passkeys::{CreationChallengeResponse, Passkey, RequestChallengeResponse, Uuid};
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
    requests::passkeys::{AddPasskey, RenamePasskey, UsePasskey},
    state::App,
    users::{User, UserStore},
};

type Result<T> = std::result::Result<T, Response<Body>>;

fn failed(e: passkeys::Error) -> Response<Body> {
    match e {
        passkeys::Error::NoCeremony => invalid("passkey", "The passkey request expired. Try again."),
        passkeys::Error::NoPasskeys => invalid("passkey", "You have no passkeys."),
        passkeys::Error::Rejected(e) => {
            tracing::debug!(error = %e, "passkey rejected");
            invalid("passkey", "The passkey couldn't be verified.")
        }
        passkeys::Error::AlreadyRegistered => invalid("passkey", "This passkey is already registered."),
        passkeys::Error::UnknownCredential => invalid("passkey", "This passkey isn't registered here."),
        passkeys::Error::Throttled(wait) => {
            invalid("passkey", format!("Too many attempts. Try again in {} seconds.", wait.as_secs().max(1)))
        }
        passkeys::Error::Other(e) => server_error(e),
    }
}

async fn log_in(cx: &App, auth: &Auth<User>, user_id: i64, remember: bool) -> Result<Redirect> {
    let users = UserStore { pool: cx.pool.clone() };
    let Some(user) = users.find(user_id).await.map_err(server_error)? else {
        return Err(invalid("passkey", "This passkey isn't registered here."));
    };
    if remember {
        auth.login_remember(&user);
    } else {
        auth.login(&user);
    }
    Ok(Redirect::to(auth.intended("/")))
}

/// Props for `account/passkeys-create` (page built in floor 6).
#[derive(Serialize)]
pub struct AddPage {
    email: String,
}

/// `GET /account/passkeys/create`.
pub async fn add_page(user: Authed<User>) -> inertia::Page<AddPage> {
    inertia::render("account/passkeys-create", AddPage { email: user.email.clone() })
}

/// `POST /account/passkeys/options`. Sudo mode: a passkey added on a stolen session
/// would be a lasting way in.
pub async fn add_options(
    cx: Cx<App>,
    user: RecentlyConfirmed<User>,
    session: Session,
) -> Result<Json<CreationChallengeResponse>> {
    let display = user.name.clone().unwrap_or_else(|| user.email.clone());
    Ok(Json(cx.passkeys.start_registration(&session, user.id, &user.email, &display).await.map_err(failed)?))
}

/// `POST /account/passkeys`.
pub async fn add(
    cx: Cx<App>,
    ip: ClientIp,
    user: RecentlyConfirmed<User>,
    session: Session,
    input: Valid<Json<AddPasskey>>,
) -> Result<Redirect> {
    cx.passkeys.finish_registration(&session, user.id, input.name.trim(), &input.credential).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::PasskeyAdded).await;
    Ok(Redirect::to_route("account"))
}

/// `PATCH /account/passkeys/{passkey}`.
pub async fn rename(
    cx: Cx<App>,
    user: Authed<User>,
    Path(passkey): Path<Uuid<Passkey>>,
    input: Valid<Json<RenamePasskey>>,
) -> Result<Redirect> {
    match cx.passkeys.rename(user.id, passkey, input.name.trim()).await.map_err(failed)? {
        true => Ok(Redirect::to_route("account")),
        false => Err(StatusCode::NOT_FOUND.into_response()),
    }
}

/// `DELETE /account/passkeys/{passkey}`. Sudo mode.
pub async fn remove(
    cx: Cx<App>,
    ip: ClientIp,
    user: RecentlyConfirmed<User>,
    Path(passkey): Path<Uuid<Passkey>>,
) -> Result<Redirect> {
    match cx.passkeys.remove(user.id, passkey).await.map_err(failed)? {
        true => {
            crate::activity::account(&cx, user.id, Some(ip), Activity::PasskeyRemoved).await;
            Ok(Redirect::to_route("account"))
        }
        false => Err(StatusCode::NOT_FOUND.into_response()),
    }
}

/// `POST /login/passkey/options`: passwordless. No username: the browser offers the
/// passkeys it holds for this site.
pub async fn login_options(cx: Cx<App>, session: Session) -> Result<Json<RequestChallengeResponse>> {
    Ok(Json(cx.passkeys.start_login(&session).map_err(failed)?))
}

/// `POST /login/passkey`. A passkey verifies the person itself (PIN or biometrics), so
/// there is no two-factor challenge after it.
pub async fn login(
    cx: Cx<App>,
    auth: Auth<User>,
    session: Session,
    ip: ClientIp,
    input: Valid<Json<UsePasskey>>,
) -> Result<Redirect> {
    let used = cx.passkeys.finish_login(&session, Some(ip.0), &input.credential).await.map_err(failed)?;
    crate::activity::account(&cx, used.user_id, Some(ip), Activity::SignedIn { method: SignInMethod::Passkey }).await;
    log_in(&cx, &auth, used.user_id, false).await
}

/// `POST /two-factor/passkey/options`: on the challenge page, instead of a code.
pub async fn second_factor_options(cx: Cx<App>, session: Session) -> Result<Json<RequestChallengeResponse>> {
    let Some(user) = cx.two_factor.pending(&session) else { return Err(StatusCode::CONFLICT.into_response()) };
    Ok(Json(cx.passkeys.start_authentication(&session, user).await.map_err(failed)?))
}

/// `POST /two-factor/passkey`. With `trust`, this browser skips the challenge for a while.
pub async fn second_factor(
    cx: Cx<App>,
    auth: Auth<User>,
    session: Session,
    device: Device,
    ip: ClientIp,
    input: Valid<Json<UsePasskey>>,
) -> Result<Response<Body>> {
    let tf = &cx.two_factor;
    let Some(user) = tf.pending(&session) else { return Ok(Redirect::to_route("login").into_response()) };
    let ip = Some(ip.0);
    cx.passkeys.finish_authentication(&session, ip, user, &input.credential).await.map_err(failed)?;
    let Ok(passed) = tf.pass(&session) else { return Ok(Redirect::to_route("login").into_response()) };
    let mut res = log_in(&cx, &auth, passed.user_id, passed.remember).await?.into_response();
    if input.trust {
        let cookie = tf.trust(passed.user_id, &device, ip).await.map_err(server_error)?;
        res.headers_mut().append(header::SET_COOKIE, HeaderValue::from_str(&cookie).map_err(server_error)?);
    }
    Ok(res)
}

/// `POST /account/confirm-password/passkey/options`: sudo mode with a passkey.
pub async fn confirm_options(
    cx: Cx<App>,
    user: Authed<User>,
    session: Session,
) -> Result<Json<RequestChallengeResponse>> {
    Ok(Json(cx.passkeys.start_authentication(&session, user.id).await.map_err(failed)?))
}

/// `POST /account/confirm-password/passkey`.
pub async fn confirm(
    cx: Cx<App>,
    auth: Auth<User>,
    user: Authed<User>,
    session: Session,
    ip: ClientIp,
    input: Valid<Json<UsePasskey>>,
) -> Result<Redirect> {
    cx.passkeys.finish_authentication(&session, Some(ip.0), user.id, &input.credential).await.map_err(failed)?;
    auth.mark_confirmed().map_err(server_error)?;
    Ok(Redirect::to(auth.intended("/account")))
}
