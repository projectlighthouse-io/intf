//! Passkeys: passwordless sign-in, a passkey as the second factor, sudo mode with a
//! passkey, and managing them on the account, on [`identity::passkeys`]. Adapted from the
//! toolkit's `passkeys` stubs.
//!
//! Each ceremony is two requests: `*_options` answers the JSON options for
//! `navigator.credentials.create/get` (keeping the challenge in the session), then the
//! browser posts `credential.toJSON()` back. Failed answers are limited per IP (sign-in) or
//! user and IP (second factor, confirmation) by `[rate_limits] login`.

use domain::activity::{Activity, SignInMethod};
use identity::passkeys::{
    CreationChallengeResponse, PasskeyError, PublicKeyCredential, RegisterPublicKeyCredential, RequestChallengeResponse,
};
use laravel::{
    auth::{Auth, Authenticated},
    axum::Json,
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use serde::{Serialize, de::DeserializeOwned};

use super::{Result, invalid, server_error, to, two_factor::Device};
use crate::{
    client_ip::{ClientIp, Visitor},
    edge::Intf,
    guard::{AuthUser, Users},
    requests::passkeys::{AddPasskey, RenamePasskey, UsePasskey},
    state::App,
    sudo::RecentlyConfirmed,
    web::WebSession,
};

fn failed(e: PasskeyError) -> laravel::Error {
    match e {
        PasskeyError::NoCeremony => invalid("passkey", "The passkey request expired. Try again."),
        PasskeyError::NoPasskeys => invalid("passkey", "You have no passkeys."),
        PasskeyError::Rejected(e) => {
            tracing::debug!(error = %e, "passkey rejected");
            invalid("passkey", "The passkey couldn't be verified.")
        }
        PasskeyError::AlreadyRegistered => invalid("passkey", "This passkey is already registered."),
        PasskeyError::UnknownCredential => invalid("passkey", "This passkey isn't registered here."),
        other => server_error(other),
    }
}

/// The browser's credential, as webauthn-rs reads it. One that doesn't parse is a `400`, as a
/// body that didn't parse was before.
fn credential<T: DeserializeOwned>(value: &serde_json::Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|_| laravel::abort(400))
}

/// Run a ceremony's last step under the login limiter: refused while over it, counted when
/// the answer fails, cleared when it passes. A server failure isn't the user's.
async fn limited<T>(
    cx: &App,
    key: String,
    finish: impl Future<Output = std::result::Result<T, PasskeyError>>,
) -> Result<T> {
    let limiter = &cx.login_limiter;
    let check = limiter.check(&key).await.map_err(server_error)?;
    if !check.allowed {
        return Err(invalid(
            "passkey",
            format!("Too many attempts. Try again in {} seconds.", check.retry_after.as_secs().max(1)),
        ));
    }
    let result = finish.await;
    match &result {
        Ok(_) => limiter.clear(&key).await.map_err(server_error)?,
        Err(PasskeyError::Database(_) | PasskeyError::State(_) | PasskeyError::Start(_) | PasskeyError::Config(_)) => {}
        Err(_) => drop(limiter.hit(&key).await.map_err(server_error)?),
    }
    result.map_err(failed)
}

async fn log_in(auth: &Auth<AuthUser>, session: &Session, user_id: i64, remember: bool) -> Result<Redirect> {
    let Some(user) = laravel::auth::UserProvider::find(&Users, &user_id).await? else {
        return Err(invalid("passkey", "This passkey isn't registered here."));
    };
    crate::guard::login(auth, &user, remember).await?;
    Ok(to(crate::sudo::intended(session, "/")))
}

/// Props for `account/passkeys-create` (page built in floor 6).
#[derive(Serialize)]
pub struct AddPage {
    email: String,
}

/// `GET /account/passkeys/create`.
pub async fn add_page(Authenticated(user): Authenticated<AuthUser>) -> inertia::Page {
    inertia::render("account/passkeys-create", AddPage { email: user.email.clone() })
}

/// `POST /account/passkeys/options`. Sudo mode: a passkey added on a stolen session
/// would be a lasting way in.
pub async fn add_options(
    cx: Intf,
    RecentlyConfirmed(user): RecentlyConfirmed,
    session: Session,
) -> Result<Json<CreationChallengeResponse>> {
    let display = user.name.clone().unwrap_or_else(|| user.email.clone());
    let options =
        cx.passkeys.start_registration(&WebSession(session), user.id, &user.email, &display).await.map_err(failed)?;
    Ok(Json(options))
}

/// `POST /account/passkeys`.
pub async fn add(
    cx: Intf,
    ip: ClientIp,
    RecentlyConfirmed(user): RecentlyConfirmed,
    session: Session,
    input: Valid<AddPasskey>,
) -> Result<Redirect> {
    let answer: RegisterPublicKeyCredential = credential(&input.credential)?;
    cx.passkeys.finish_registration(&WebSession(session), user.id, input.name.trim(), &answer).await.map_err(failed)?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::PasskeyAdded).await;
    Ok(to("/account"))
}

/// `PATCH /account/passkeys/{passkey}`.
pub async fn rename(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    Params(passkey): Params<uuid::Uuid>,
    input: Valid<RenamePasskey>,
) -> Result<Redirect> {
    match cx.passkeys.rename(user.id, passkey, input.name.trim()).await.map_err(failed)? {
        true => Ok(to("/account")),
        false => Err(super::not_found()),
    }
}

/// `DELETE /account/passkeys/{passkey}`. Sudo mode.
pub async fn remove(
    cx: Intf,
    ip: ClientIp,
    RecentlyConfirmed(user): RecentlyConfirmed,
    Params(passkey): Params<uuid::Uuid>,
) -> Result<Redirect> {
    match cx.passkeys.remove(user.id, passkey).await.map_err(failed)? {
        true => {
            crate::activity::account(&cx, user.id, Some(ip), Activity::PasskeyRemoved).await;
            Ok(to("/account"))
        }
        false => Err(super::not_found()),
    }
}

/// `POST /login/passkey/options`: passwordless. No username: the browser offers the
/// passkeys it holds for this site.
pub async fn login_options(cx: Intf, session: Session) -> Result<Json<RequestChallengeResponse>> {
    Ok(Json(cx.passkeys.start_login(&WebSession(session)).map_err(failed)?))
}

/// `POST /login/passkey`. A passkey verifies the person itself (PIN or biometrics), so
/// there is no two-factor challenge after it.
pub async fn login(
    cx: Intf,
    auth: Auth<AuthUser>,
    session: Session,
    who: Visitor,
    input: Valid<UsePasskey>,
) -> Result<Redirect> {
    let answer: PublicKeyCredential = credential(&input.credential)?;
    let web = WebSession(session.clone());
    let used = limited(&cx, format!("passkeys:login|{}", who.ip.0), cx.passkeys.finish_login(&web, &answer)).await?;
    crate::activity::signed_in(&cx, used.user_id, &who, SignInMethod::Passkey).await;
    log_in(&auth, &session, used.user_id, false).await
}

/// `POST /two-factor/passkey/options`: on the challenge page, instead of a code.
pub async fn second_factor_options(cx: Intf, session: Session) -> Result<Json<RequestChallengeResponse>> {
    let web = WebSession(session);
    let Some(pending) = cx.two_factor.pending(&web) else { return Err(laravel::abort(409)) };
    Ok(Json(cx.passkeys.start_authentication(&web, pending.user_id).await.map_err(failed)?))
}

/// `POST /two-factor/passkey`. With `trust`, this browser skips the challenge for a while.
pub async fn second_factor(
    cx: Intf,
    auth: Auth<AuthUser>,
    session: Session,
    device: Device,
    ip: ClientIp,
    input: Valid<UsePasskey>,
) -> Result<Response> {
    let answer: PublicKeyCredential = credential(&input.credential)?;
    let tf = &cx.two_factor;
    let web = WebSession(session.clone());
    let Some(pending) = tf.pending(&web) else { return Ok(to("/login").into_response()) };
    let user = pending.user_id;
    let key = format!("passkeys:second-factor:{user}|{}", ip.0);
    limited(&cx, key, cx.passkeys.finish_authentication(&web, user, &answer)).await?;
    let Ok(passed) = tf.pass(&web) else { return Ok(to("/login").into_response()) };
    let res = log_in(&auth, &session, passed.user_id, passed.remember).await?.into_response();
    if input.trust {
        let value = tf.trust(passed.user_id, device.user_agent.as_deref(), Some(ip.0)).await.map_err(server_error)?;
        return Ok(super::two_factor::trust(res, &cx, value));
    }
    Ok(res)
}

/// `POST /account/confirm-password/passkey/options`: sudo mode with a passkey.
pub async fn confirm_options(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
) -> Result<Json<RequestChallengeResponse>> {
    Ok(Json(cx.passkeys.start_authentication(&WebSession(session), user.id).await.map_err(failed)?))
}

/// `POST /account/confirm-password/passkey`.
pub async fn confirm(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
    ip: ClientIp,
    input: Valid<UsePasskey>,
) -> Result<Redirect> {
    let answer: PublicKeyCredential = credential(&input.credential)?;
    let web = WebSession(session.clone());
    let key = format!("passkeys:second-factor:{}|{}", user.id, ip.0);
    limited(&cx, key, cx.passkeys.finish_authentication(&web, user.id, &answer)).await?;
    crate::sudo::mark_confirmed(&session);
    Ok(to(crate::sudo::intended(&session, "/account")))
}
