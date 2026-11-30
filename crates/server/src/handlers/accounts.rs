//! Signing up, in and out; forgotten passwords; email verification.
//! Adapted from the toolkit's `auth` stubs; page names and props follow the UI.

use auth::{AttemptError, Auth, Authed, Remember, ResetError, VerifyError};
use domain::time::Timestamp;
use route::{Body, Cx, Json, Path, Query, Redirect, http::Response};
use serde::{Deserialize, Serialize};
use session::Session;
use validate::Valid;

use super::{invalid, limited, server_error};
use crate::{
    client_ip::ClientIp,
    mailer::deliver,
    rate_limit::{Feature, Subject},
    requests::accounts::{ForgotPassword, Login, MIN_PASSWORD, Register, ResetPassword},
    state::App,
    users::{User, UserStore},
};

type Result<T> = std::result::Result<T, Response<Body>>;

/// Flash key for a one-off status line on the next page.
pub(crate) const STATUS: &str = "status";

/// How often the "check your inbox" page reloads to notice the verified address.
const POLL_SECONDS: u64 = 5;

fn users(cx: &App) -> UserStore {
    UserStore { db: cx.db.clone() }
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
pub async fn login_page(cx: Cx<App>) -> Result<inertia::Page<LoginPage>> {
    Ok(inertia::render(
        "auth/login",
        LoginPage {
            email: None,
            can_register: can_register(&cx).await?,
        },
    ))
}

/// `POST /login`. The auth layer throttles failures per email and IP (`[rate_limits]
/// login`), checks the password off the async runtime and upgrades old hashes.
pub async fn login(cx: Cx<App>, auth: Auth<User>, input: Valid<Json<Login>>) -> Result<Redirect> {
    match auth
        .attempt(&users(&cx), input.email.trim(), &input.password, input.remember)
        .await
    {
        Ok(_) => Ok(Redirect::to(auth.intended("/"))),
        Err(AttemptError::Failed) => Err(invalid("email", "These credentials don't match an account.")),
        Err(AttemptError::Throttled(wait)) => Err(invalid(
            "email",
            format!("Too many attempts. Try again in {} seconds.", wait.as_secs().max(1)),
        )),
        Err(AttemptError::Other(e)) => Err(server_error(e)),
    }
}

/// `POST /logout`.
pub async fn logout(auth: Auth<User>) -> Redirect {
    auth.logout();
    Redirect::to_route("login")
}

/// Props for `auth/register`.
#[derive(Serialize)]
pub struct RegisterPage {
    name: Option<String>,
    email: Option<String>,
    min_password_length: usize,
}

/// `GET /register`. Closed sign-up goes to the login page.
pub async fn register_page(cx: Cx<App>) -> Result<std::result::Result<inertia::Page<RegisterPage>, Redirect>> {
    if !can_register(&cx).await? {
        return Ok(Err(Redirect::to_route("login")));
    }
    Ok(Ok(inertia::render(
        "auth/register",
        RegisterPage {
            name: None,
            email: None,
            min_password_length: MIN_PASSWORD,
        },
    )))
}

/// `POST /register`: create the account, mail the verification link, log in.
pub async fn register(cx: Cx<App>, auth: Auth<User>, ip: ClientIp, input: Valid<Json<Register>>) -> Result<Redirect> {
    // Every key part the request has, so `[rate_limits] register.by` can name any of them.
    let who = Subject {
        ip: Some(ip.0),
        email: Some(input.email.trim()),
        ..Subject::default()
    };
    cx.limits
        .hit(Feature::Register, &who)
        .await
        .map_err(|e| limited("email", e))?;

    let users = users(&cx);
    let hash = auth::hash_password(&input.password).await.map_err(server_error)?;
    let created = users
        .create_if(
            input.name.trim(),
            input.email.trim(),
            &hash,
            cx.cfg.accounts.registration_open,
        )
        .await;
    let user = match created {
        Ok(Some(user)) => user,
        // Someone else took the first account between page load and submit.
        Ok(None) => {
            return Err(invalid(
                "email",
                "Sign-up is closed. Ask the owner of this panel for an account.",
            ));
        }
        Err(e) if is_unique_violation(&e) => return Err(invalid("email", "That email already has an account.")),
        Err(e) => return Err(server_error(e)),
    };
    match auth::verification_token(&users, &user, None).await {
        Ok(token) => send_verification_link(&cx, &user.email, &token).await,
        Err(e) => tracing::error!(error = %e, "verification link"),
    }
    auth.login(&user);
    Ok(Redirect::to_route("verification.notice"))
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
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
pub async fn forgot_page(_: ()) -> inertia::Page<ForgotPage> {
    inertia::render(
        "auth/forgot-password",
        ForgotPage {
            email: None,
            sent_to: None,
            link_minutes: link_minutes(),
        },
    )
}

fn link_minutes() -> u64 {
    auth::RESET_EXPIRES.as_secs() / 60
}

/// `POST /forgot-password`. Always the same answer, so the form doesn't reveal who has
/// an account. Limited per address (`[rate_limits] password_reset`), on top of the
/// toolkit's one link a minute.
pub async fn forgot(
    cx: Cx<App>,
    ip: ClientIp,
    input: Valid<Json<ForgotPassword>>,
) -> Result<inertia::Page<ForgotPage>> {
    let email = input.email.trim();
    let who = Subject {
        ip: Some(ip.0),
        email: Some(email),
        ..Subject::default()
    };
    cx.limits
        .hit(Feature::PasswordReset, &who)
        .await
        .map_err(|e| limited("email", e))?;
    match auth::reset_link_token(&users(&cx), email).await {
        Ok((user, token)) => send_reset_link(&cx, &user.email, &token).await,
        Err(ResetError::UnknownUser | ResetError::Throttled) => {}
        Err(e) => return Err(server_error(e)),
    }
    Ok(inertia::render(
        "auth/forgot-password",
        ForgotPage {
            email: Some(email.to_owned()),
            sent_to: Some(email.to_owned()),
            link_minutes: link_minutes(),
        },
    ))
}

async fn send_reset_link(cx: &App, email: &str, token: &str) {
    let link = format!("{}/reset-password/{token}?email={}", cx.cfg.app.url, url_encode(email));
    deliver(
        cx,
        include_str!("../../../../resources/mail/reset-password.md"),
        email,
        &[("link", &link)],
    )
    .await;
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
pub async fn reset_page(Path(token): Path<String>, Query(q): Query<EmailQuery>) -> inertia::Page<ResetPage> {
    inertia::render(
        "auth/reset-password",
        ResetPage {
            email: q.email,
            token,
            min_password_length: MIN_PASSWORD,
        },
    )
}

/// `POST /reset-password`: set the password, drop "remember me" everywhere, log in here,
/// and (if asked) end every other session.
pub async fn reset(cx: Cx<App>, auth: Auth<User>, input: Valid<Json<ResetPassword>>) -> Result<Redirect> {
    let users = users(&cx);
    let user = match auth::reset_password(&users, input.email.trim(), &input.token, &input.password).await {
        Ok(user) => user,
        Err(ResetError::InvalidToken | ResetError::UnknownUser) => {
            return Err(invalid(
                "password",
                "This reset link is invalid or has expired. Ask for a new one.",
            ));
        }
        Err(e) => return Err(server_error(e)),
    };
    users.set_remember_token(user.id, None).await.map_err(server_error)?;
    users
        .password_changed(user.id, Timestamp::now().secs())
        .await
        .map_err(server_error)?;
    auth.login(&user);
    if input.sign_out_others {
        auth.revoke_other_sessions(&users.sessions())
            .await
            .map_err(server_error)?;
    }
    Ok(Redirect::to("/"))
}

/// Mail a verification link for `email` (the address being verified).
pub(crate) async fn send_verification_link(cx: &App, email: &str, token: &str) {
    let link = format!("{}/verify-email/{token}", cx.cfg.app.url);
    deliver(
        cx,
        include_str!("../../../../resources/mail/verify-email.md"),
        email,
        &[("email", email), ("link", &link)],
    )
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
    cx: Cx<App>,
    user: Authed<User>,
    session: Session,
) -> Result<std::result::Result<inertia::Page<VerifyPage>, Redirect>> {
    if user.email_verified_at.is_some() {
        return Ok(Err(Redirect::to("/")));
    }
    let last = auth::Verifications::last_verification_at(&users(&cx), user.id)
        .await
        .map_err(server_error)?;
    let every = i64::try_from(auth::VERIFY_THROTTLE.as_secs()).unwrap_or(60);
    let resend_in = last.map_or(0, |at| (at + every - Timestamp::now().secs()).max(0));
    Ok(Ok(inertia::render(
        "auth/verify-email",
        VerifyPage {
            email: user.email.clone(),
            resend_in_seconds: u64::try_from(resend_in).unwrap_or(0),
            poll_seconds: POLL_SECONDS,
            status: session.get(STATUS).ok().flatten(),
        },
    )))
}

/// `POST /email/verification-notification`: a new link, at most one a minute.
pub async fn verify_resend(cx: Cx<App>, user: Authed<User>, session: Session) -> Result<Redirect> {
    let token = auth::verification_token(&users(&cx), &user, None)
        .await
        .map_err(verify_failed)?;
    send_verification_link(&cx, &user.email, &token).await;
    flash(&session, "A new link is on its way.");
    Ok(Redirect::to_route("verification.notice"))
}

/// `GET /verify-email/{token}`: the link from the mail. Works in any browser.
pub async fn verify(cx: Cx<App>, auth: Auth<User>, session: Session, Path(token): Path<String>) -> Result<Redirect> {
    let message = match auth.verify_email(&users(&cx), &token).await {
        Ok(_) => "Your email address is verified.",
        Err(VerifyError::InvalidToken) => "This link is invalid or has expired. Ask for a new one.",
        Err(VerifyError::EmailTaken) => "That address now belongs to another account.",
        Err(e) => return Err(verify_failed(e)),
    };
    flash(&session, message);
    Ok(match auth.user() {
        Some(_) => Redirect::to("/"),
        None => Redirect::to_route("login"),
    })
}

pub(crate) fn verify_failed(e: VerifyError) -> Response<Body> {
    match e {
        VerifyError::AlreadyVerified => invalid("email", "Your email address is already verified."),
        VerifyError::Throttled(wait) => invalid(
            "email",
            format!("Wait {} seconds before asking for another link.", wait.as_secs().max(1)),
        ),
        VerifyError::EmailTaken => invalid("email", "That email already has an account."),
        VerifyError::InvalidToken => invalid("email", "This link is invalid or has expired."),
        VerifyError::Other(e) => server_error(e),
    }
}

pub(crate) fn flash(session: &Session, message: &str) {
    if let Err(e) = session.flash(STATUS, message) {
        tracing::error!(error = %e, "flash");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn url_encode_escapes_reserved() {
        assert_eq!(super::url_encode("a+b@x.io"), "a%2Bb%40x.io");
    }
}
