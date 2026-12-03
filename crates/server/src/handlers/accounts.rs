//! Signing up, in and out; forgotten passwords; email verification.
//! Adapted from the toolkit's `auth` stubs; page names and props follow the UI.

use domain::time::Timestamp;
use laravel::{
    auth::{Auth, Authenticated},
    axum::extract::Query,
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use serde::{Deserialize, Serialize};

use super::{Result, invalid, limited, server_error, to};
use crate::{
    client_ip::ClientIp,
    edge::Intf,
    guard::AuthUser,
    mailer::deliver,
    rate_limit::{Feature, Subject},
    requests::accounts::{ForgotPassword, Register, ResetPassword},
    state::App,
    users::{RESET_EXPIRES, ResetError, UserStore, VERIFY_THROTTLE, VerifyError},
};

/// Flash key for a one-off status line on the next page.
pub(crate) const STATUS: &str = "status";

/// How often the "check your inbox" page reloads to notice the verified address.
const POLL_SECONDS: u64 = 5;

pub(crate) fn users(cx: &App) -> UserStore {
    UserStore { pool: cx.pool.clone() }
}

/// Sign-up is open until the first account exists, then only if config says so.
async fn can_register(cx: &App) -> Result<bool> {
    Ok(cx.cfg.accounts.registration_open || !users(cx).any().await.map_err(server_error)?)
}

/// Props for `auth/login`.
#[derive(Serialize)]
pub struct LoginPage {
    email: Option<String>,
    can_register: bool,
}

/// `GET /login`.
pub async fn login_page(cx: Intf) -> Result<inertia::Page> {
    Ok(inertia::render("auth/login", LoginPage { email: None, can_register: can_register(&cx).await? }))
}

/// `POST /logout`: the session ends for good and "remember me" stops working everywhere.
pub async fn logout(
    cx: Intf,
    ip: ClientIp,
    Authenticated(user): Authenticated<AuthUser>,
    auth: Auth<AuthUser>,
) -> Result<Redirect> {
    crate::activity::account(&cx, user.id, Some(ip), domain::activity::Activity::SignedOut).await;
    auth.logout().await?;
    Ok(to("/login"))
}

/// Props for `auth/register`.
#[derive(Serialize)]
pub struct RegisterPage {
    name: Option<String>,
    email: Option<String>,
    min_password_length: usize,
}

/// `GET /register`. Closed sign-up goes to the login page.
pub async fn register_page(cx: Intf) -> Result<Response> {
    if !can_register(&cx).await? {
        return Ok(to("/login").into_response());
    }
    Ok(inertia::render(
        "auth/register",
        RegisterPage { name: None, email: None, min_password_length: cx.cfg.accounts.min_password_length },
    )
    .into_response())
}

/// `POST /register`: create the account, mail the verification link, sign in.
pub async fn register(cx: Intf, auth: Auth<AuthUser>, ip: ClientIp, input: Valid<Register>) -> Result<Redirect> {
    cx.cfg.accounts.check_password(&input.password).map_err(|m| invalid("password", m))?;
    // Every key part the request has, so `[rate_limits] register.by` can name any of them.
    let who = Subject { ip: Some(ip.0), email: Some(input.email.trim()), ..Subject::default() };
    cx.limits.hit(Feature::Register, &who).await.map_err(|e| limited("email", e))?;

    let users = users(&cx);
    let hash = laravel::hash::make(input.password.as_str()).await?;
    let created =
        users.create_if(input.name.trim(), input.email.trim(), hash.as_str(), cx.cfg.accounts.registration_open).await;
    let user = match created {
        Ok(Some(user)) => user,
        // Someone else took the first account between page load and submit.
        Ok(None) => {
            return Err(invalid("email", "Sign-up is closed. Ask the owner of this panel for an account."));
        }
        Err(e) if is_unique_violation(&e) => return Err(invalid("email", "That email already has an account.")),
        Err(e) => return Err(server_error(e)),
    };
    match users.verification_token(&user, None).await {
        Ok(token) => send_verification_link(&cx, &user.email, &token).await,
        Err(e) => tracing::error!(error = %e, "verification link"),
    }
    crate::guard::login(&auth, &AuthUser::from(user), false).await?;
    Ok(to("/verify-email"))
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(sqlx::error::DatabaseError::is_unique_violation)
}

/// Props for `auth/forgot-password`.
#[derive(Serialize)]
pub struct ForgotPage {
    email: Option<String>,
    /// Set after a request: "check this inbox". Shown whether or not the account exists.
    sent_to: Option<String>,
    link_minutes: u64,
}

/// `GET /forgot-password`.
pub async fn forgot_page() -> inertia::Page {
    inertia::render("auth/forgot-password", ForgotPage { email: None, sent_to: None, link_minutes: link_minutes() })
}

fn link_minutes() -> u64 {
    RESET_EXPIRES.as_secs() / 60
}

/// `POST /forgot-password`. Always the same answer, so the form doesn't reveal who has
/// an account. Limited per address (`[rate_limits] password_reset`), on top of one link a
/// minute.
pub async fn forgot(cx: Intf, ip: ClientIp, input: Valid<ForgotPassword>) -> Result<inertia::Page> {
    let email = input.email.trim();
    let who = Subject { ip: Some(ip.0), email: Some(email), ..Subject::default() };
    cx.limits.hit(Feature::PasswordReset, &who).await.map_err(|e| limited("email", e))?;
    match users(&cx).reset_link_token(email).await {
        Ok((user, token)) => send_reset_link(&cx, &user.email, &token).await,
        Err(ResetError::UnknownUser | ResetError::Throttled) => {}
        Err(e) => return Err(server_error(e)),
    }
    Ok(inertia::render(
        "auth/forgot-password",
        ForgotPage { email: Some(email.to_owned()), sent_to: Some(email.to_owned()), link_minutes: link_minutes() },
    ))
}

async fn send_reset_link(cx: &App, email: &str, token: &str) {
    let link = format!("{}/reset-password/{token}?email={}", cx.cfg.app.url, url_encode(email));
    deliver(include_str!("../../../../resources/mail/reset-password.md"), email, &[("link", &link)]).await;
}

/// Percent-encode everything outside the unreserved set.
fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// `?email=` on the reset link.
#[derive(Deserialize)]
pub struct EmailQuery {
    #[serde(default)]
    email: String,
}

/// Props for `auth/reset-password`.
#[derive(Serialize)]
pub struct ResetPage {
    email: String,
    token: String,
    min_password_length: usize,
}

/// `GET /reset-password/{token}`.
pub async fn reset_page(cx: Intf, Params(token): Params<String>, Query(q): Query<EmailQuery>) -> inertia::Page {
    inertia::render(
        "auth/reset-password",
        ResetPage { email: q.email, token, min_password_length: cx.cfg.accounts.min_password_length },
    )
}

/// `POST /reset-password`: set the password, drop "remember me" everywhere, sign in here,
/// and end every other session: a reset is how someone takes their account back, so a session
/// someone else holds must not outlive it.
pub async fn reset(cx: Intf, auth: Auth<AuthUser>, ip: ClientIp, input: Valid<ResetPassword>) -> Result<Redirect> {
    cx.cfg.accounts.check_password(&input.password).map_err(|m| invalid("password", m))?;
    let users = users(&cx);
    let hash = laravel::hash::make(input.password.as_str()).await?;
    let user = match users.reset_password(input.email.trim(), &input.token, hash.as_str()).await {
        Ok(user) => user,
        Err(ResetError::InvalidToken | ResetError::UnknownUser) => {
            return Err(invalid("password", "This reset link is invalid or has expired. Ask for a new one."));
        }
        Err(e) => return Err(server_error(e)),
    };
    users.forget_remember_token(user.id).await.map_err(server_error)?;
    users.password_changed(user.id, Timestamp::now().secs()).await.map_err(server_error)?;
    crate::activity::account(&cx, user.id, Some(ip), domain::activity::Activity::PasswordChanged).await;
    // The new hash and token: sessions and remember cookies made before don't match them.
    let user = users.by_id(user.id).await.map_err(server_error)?.ok_or_else(super::not_found)?;
    crate::guard::login(&auth, &AuthUser::from(user.clone()), false).await?;
    crate::sessions::end_others(&cx.pool, user.id, None).await.map_err(server_error)?;
    Ok(to("/"))
}

/// Mail a verification link for `email` (the address being verified).
pub(crate) async fn send_verification_link(cx: &App, email: &str, token: &str) {
    let link = format!("{}/verify-email/{token}", cx.cfg.app.url);
    deliver(include_str!("../../../../resources/mail/verify-email.md"), email, &[("email", email), ("link", &link)])
        .await;
}

/// Props for `auth/verify-email`.
#[derive(Serialize)]
pub struct VerifyPage {
    email: String,
    /// Until "Resend" works again.
    resend_in_seconds: u64,
    /// The page reloads this often, to move on once the link is opened elsewhere.
    poll_seconds: u64,
    status: Option<String>,
}

/// `GET /verify-email`: "check your inbox". Verified users move on.
pub async fn verify_notice(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
) -> Result<Response> {
    if user.email_verified_at.is_some() {
        return Ok(to("/").into_response());
    }
    let last = users(&cx).last_verification_at(user.id).await.map_err(server_error)?;
    let every = i64::try_from(VERIFY_THROTTLE.as_secs()).unwrap_or(60);
    let resend_in = last.map_or(0, |at| (at + every - Timestamp::now().secs()).max(0));
    Ok(inertia::render(
        "auth/verify-email",
        VerifyPage {
            email: user.email.clone(),
            resend_in_seconds: u64::try_from(resend_in).unwrap_or(0),
            poll_seconds: POLL_SECONDS,
            status: session.get(STATUS),
        },
    )
    .into_response())
}

/// `POST /email/verification-notification`: a new link, at most one a minute.
pub async fn verify_resend(
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
) -> Result<Redirect> {
    let token = users(&cx).verification_token(&user, None).await.map_err(verify_failed)?;
    send_verification_link(&cx, &user.email, &token).await;
    flash(&session, "A new link is on its way.");
    Ok(to("/verify-email"))
}

/// `GET /verify-email/{token}`: the link from the mail. Works in any browser.
pub async fn verify(
    cx: Intf,
    auth: Auth<AuthUser>,
    session: Session,
    Params(token): Params<String>,
) -> Result<Redirect> {
    let message = match users(&cx).verify_email(&token).await {
        Ok(_) => "Your email address is verified.",
        Err(VerifyError::InvalidToken) => "This link is invalid or has expired. Ask for a new one.",
        Err(VerifyError::EmailTaken) => "That address now belongs to another account.",
        Err(e) => return Err(verify_failed(e)),
    };
    flash(&session, message);
    Ok(match auth.user().await? {
        Some(_) => to("/"),
        None => to("/login"),
    })
}

pub(crate) fn verify_failed(e: VerifyError) -> laravel::Error {
    match e {
        VerifyError::AlreadyVerified => invalid("email", "Your email address is already verified."),
        VerifyError::Throttled(wait) => {
            invalid("email", format!("Wait {} seconds before asking for another link.", wait.as_secs().max(1)))
        }
        VerifyError::EmailTaken => invalid("email", "That email already has an account."),
        VerifyError::InvalidToken => invalid("email", "This link is invalid or has expired."),
        VerifyError::Other(e) => server_error(e),
    }
}

pub(crate) fn flash(session: &Session, message: &str) {
    session.flash(STATUS, message);
}

#[cfg(test)]
mod tests {
    #[test]
    fn url_encode_escapes_reserved() {
        assert_eq!(super::url_encode("a+b@x.io"), "a%2Bb%40x.io");
    }
}
