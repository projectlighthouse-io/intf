//! The account page and what hangs off it: profile, password, sudo mode, sessions.

use auth::{Auth, Authed, ChangeError, RecentlyConfirmed};
use domain::{
    activity::Activity,
    time::{Rfc3339, Timestamp},
};
use route::{Body, Cx, IntoResponse, Json, Path, Redirect, http::Response, http::StatusCode};
use serde::Serialize;
use session::Session;
use validate::Valid;

use super::{
    accounts::{flash, send_verification_link, verify_failed},
    invalid, server_error,
};
use crate::{
    client_ip::ClientIp,
    requests::accounts::{ChangePassword, ConfirmPassword, UpdateProfile},
    state::App,
    users::{User, UserStore},
};

type Result<T> = std::result::Result<T, Response<Body>>;

fn users(cx: &App) -> UserStore {
    UserStore { pool: cx.pool.clone() }
}

/// Name and address.
#[derive(Serialize)]
pub struct Profile {
    name: String,
    email: String,
}

/// Two-factor at a glance.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "account.ts")]
pub struct TwoFactorState {
    enabled: bool,
    backup_codes_left: u32,
}

/// One signed-in browser.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "account.ts")]
pub struct AccountSession {
    #[ts(type = "string")]
    uuid: uuid::Uuid,
    /// "Firefox on macOS".
    device: String,
    /// Where it was last seen from. An IP until there's a place lookup.
    place: String,
    last_active_at: Rfc3339,
    /// This browser.
    current: bool,
}

/// A passkey as the account page lists it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "account.ts", rename = "Passkey")]
pub struct PasskeyItem {
    #[ts(type = "string")]
    uuid: db::Uuid<passkeys::Passkey>,
    name: String,
}

/// An API token as the account page lists it.
#[derive(Serialize, ts_rs::TS)]
#[ts(export, export_to = "account.ts", rename = "ApiToken")]
pub struct ApiTokenItem {
    #[ts(type = "string")]
    uuid: db::Uuid<crate::api_tokens::ApiToken>,
    name: String,
    #[ts(type = "string[]")]
    scopes: Vec<crate::api_tokens::Scope>,
    last_used_at: Option<Rfc3339>,
    expires_at: Option<Rfc3339>,
}

/// The pool the page is shown in, for the layout.
#[derive(Serialize)]
pub struct PoolLink {
    uuid: domain::ids::PoolUuid,
    name: String,
}

/// Props for `account/show`.
#[derive(Serialize)]
pub struct AccountPage {
    /// `None` until pools exist (floor 3).
    pool: Option<PoolLink>,
    profile: Profile,
    password_changed_at: Option<Rfc3339>,
    two_factor: TwoFactorState,
    passkeys: Vec<PasskeyItem>,
    sessions: Vec<AccountSession>,
    api_tokens: Vec<ApiTokenItem>,
    /// The token just made, with its secret: this page load only.
    created_token: Option<super::api_tokens::CreatedToken>,
    status: Option<String>,
}

/// `GET /account`.
pub async fn show(
    cx: Cx<App>,
    user: Authed<User>,
    current: teams::CurrentTeam<crate::access::TeamRole>,
    session: Session,
) -> Result<inertia::Page<AccountPage>> {
    // The settings tabs belong to a pool: the current team's first, if it has one.
    let pool = match current.as_ref() {
        Some(team) => domain::store::PoolStore::pools(&cx.store, domain::ids::TeamId(team.team.id))
            .await
            .map_err(server_error)?
            .into_iter()
            .next()
            .map(|p| PoolLink { uuid: p.uuid, name: p.name }),
        None => None,
    };
    let current = session.public_id();
    let mut devices = session::Devices::devices(&users(&cx).sessions(), user.id).await.map_err(server_error)?;
    devices.sort_by_key(|d| std::cmp::Reverse(d.last_seen_at));
    let sessions = devices
        .into_iter()
        .map(|d| AccountSession {
            uuid: d.public_id,
            device: describe_user_agent(d.user_agent.as_deref().unwrap_or_default()),
            place: d.ip.unwrap_or_else(|| "unknown".into()),
            last_active_at: Rfc3339(Timestamp(d.last_seen_at)),
            current: Some(d.public_id) == current,
        })
        .collect();
    let api_tokens = users(&cx)
        .api_tokens(user.id)
        .await
        .map_err(server_error)?
        .into_iter()
        .map(|t| ApiTokenItem {
            uuid: t.uuid,
            name: t.name,
            scopes: t.scopes.0,
            last_used_at: t.last_used_at.map(|s| Rfc3339(Timestamp(s))),
            expires_at: t.expires_at.map(|s| Rfc3339(Timestamp(s))),
        })
        .collect();
    let status = cx.two_factor.status(user.id).await.map_err(server_error)?;
    let passkeys = cx
        .passkeys
        .passkeys(user.id)
        .await
        .map_err(server_error)?
        .into_iter()
        .map(|p| PasskeyItem { uuid: p.public_id, name: p.name })
        .collect();
    let two_factor = TwoFactorState {
        enabled: status.enabled,
        backup_codes_left: u32::try_from(status.backup_codes_left).unwrap_or(u32::MAX),
    };
    Ok(inertia::render(
        "account/show",
        AccountPage {
            pool,
            profile: Profile { name: user.name.clone().unwrap_or_default(), email: user.email.clone() },
            password_changed_at: user.password_changed_at.map(|t| Rfc3339(Timestamp(t))),
            two_factor,
            passkeys,
            sessions,
            api_tokens,
            created_token: session.get(super::api_tokens::CREATED).ok().flatten(),
            status: session.get(super::accounts::STATUS).ok().flatten(),
        },
    ))
}

/// `PATCH /account`. Needs sudo mode: an address change hands over the account. A new
/// address gets a verification link and replaces the old one once opened.
pub async fn update(
    cx: Cx<App>,
    user: RecentlyConfirmed<User>,
    session: Session,
    input: Valid<Json<UpdateProfile>>,
) -> Result<Redirect> {
    let users = users(&cx);
    users.set_name(user.id, input.name.trim()).await.map_err(server_error)?;
    let email = input.email.trim();
    if !email.eq_ignore_ascii_case(&user.email) {
        let token = auth::verification_token(&users, &user, Some(email)).await.map_err(verify_failed)?;
        send_verification_link(&cx, email, &token).await;
        flash(&session, &format!("We sent a link to {email}. Your address changes once you open it."));
    }
    Ok(Redirect::to_route("account"))
}

/// Props for `account/password` (page built in floor 6).
#[derive(Serialize)]
pub struct PasswordPage {
    /// `false` for passkey- or provider-only accounts: set one with "forgot password".
    has_password: bool,
    min_password_length: usize,
}

/// `GET /account/password`.
pub async fn password_page(cx: Cx<App>, user: Authed<User>) -> inertia::Page<PasswordPage> {
    inertia::render(
        "account/password",
        PasswordPage {
            has_password: user.password_hash.is_some(),
            min_password_length: cx.cfg.accounts.min_password_length,
        },
    )
}

/// `POST /account/password`. The session gets a new id and "remember me" stops working
/// everywhere; this browser stays signed in.
pub async fn change_password(
    cx: Cx<App>,
    ip: ClientIp,
    auth: Auth<User>,
    session: Session,
    input: Valid<Json<ChangePassword>>,
) -> Result<Redirect> {
    cx.cfg.accounts.check_password(&input.password).map_err(|m| invalid("password", m))?;
    let users = users(&cx);
    match auth.change_password(&users, &input.current_password, &input.password).await {
        Ok(()) => {}
        Err(ChangeError::WrongPassword) => {
            return Err(invalid("current_password", "That's not your current password."));
        }
        Err(ChangeError::NoPassword) => {
            return Err(invalid(
                "current_password",
                "This account has no password yet. Use “Forgot password” to set one.",
            ));
        }
        Err(ChangeError::NotLoggedIn) => return Err(StatusCode::UNAUTHORIZED.into_response()),
        Err(ChangeError::Other(e)) => return Err(server_error(e)),
    }
    if let Some(user) = auth.user() {
        users.password_changed(user.id, Timestamp::now().secs()).await.map_err(server_error)?;
        crate::activity::account(&cx, user.id, Some(ip), Activity::PasswordChanged).await;
    }
    flash(&session, "Password changed.");
    Ok(Redirect::to_route("account"))
}

/// Props for `auth/confirm-password` (page built in floor 6).
#[derive(Serialize)]
pub struct ConfirmPage {
    email: String,
    /// `false`: confirm with a passkey instead.
    has_password: bool,
}

/// `GET /account/confirm-password`: sudo mode. Pages that change who controls the
/// account send people here first, then back.
pub async fn confirm_page(user: Authed<User>) -> inertia::Page<ConfirmPage> {
    inertia::render(
        "auth/confirm-password",
        ConfirmPage { email: user.email.clone(), has_password: user.password_hash.is_some() },
    )
}

/// `POST /account/confirm-password`.
pub async fn confirm(cx: Cx<App>, auth: Auth<User>, input: Valid<Json<ConfirmPassword>>) -> Result<Redirect> {
    match auth.confirm_password(&users(&cx), &input.password).await {
        Ok(()) => Ok(Redirect::to(auth.intended("/account"))),
        Err(ChangeError::WrongPassword | ChangeError::NoPassword) => {
            Err(invalid("password", "That's not your password."))
        }
        Err(ChangeError::NotLoggedIn) => Err(StatusCode::UNAUTHORIZED.into_response()),
        Err(ChangeError::Other(e)) => Err(server_error(e)),
    }
}

/// `DELETE /account/sessions/{session}`: sign one browser out. Sudo mode, so a stolen
/// session can't lock the owner out.
pub async fn end_session(
    cx: Cx<App>,
    auth: Auth<User>,
    _: RecentlyConfirmed<User>,
    Path(id): Path<uuid::Uuid>,
) -> Result<Redirect> {
    match auth.revoke_session(&users(&cx).sessions(), id).await.map_err(server_error)? {
        true => Ok(Redirect::to_route("account")),
        false => Err(StatusCode::NOT_FOUND.into_response()),
    }
}

/// `DELETE /account/sessions`: sign out everywhere else.
pub async fn end_other_sessions(cx: Cx<App>, auth: Auth<User>, _: RecentlyConfirmed<User>) -> Result<Redirect> {
    auth.revoke_other_sessions(&users(&cx).sessions()).await.map_err(server_error)?;
    Ok(Redirect::to_route("account"))
}

/// "Firefox on macOS" from a user agent. Good enough to recognise your own browsers.
pub fn describe_user_agent(ua: &str) -> String {
    let browser =
        [("Edg/", "Edge"), ("Firefox/", "Firefox"), ("Chrome/", "Chrome"), ("Safari/", "Safari"), ("curl/", "curl")]
            .iter()
            .find(|(needle, _)| ua.contains(needle))
            .map_or("Unknown browser", |(_, name)| name);
    let os = [
        ("iPhone", "iOS"),
        ("iPad", "iPadOS"),
        ("Android", "Android"),
        ("Mac OS X", "macOS"),
        ("Windows", "Windows"),
        ("Linux", "Linux"),
    ]
    .iter()
    .find(|(needle, _)| ua.contains(needle))
    .map(|(_, name)| *name);
    match os {
        Some(os) => format!("{browser} on {os}"),
        None => browser.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::describe_user_agent as d;

    #[test]
    fn user_agents() {
        let mac_ff = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14.5; rv:132.0) Gecko/20100101 Firefox/132.0";
        let win_chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        assert_eq!(d(mac_ff), "Firefox on macOS");
        assert_eq!(d(win_chrome), "Chrome on Windows");
        assert_eq!(d(iphone), "Safari on iOS");
        assert_eq!(d(""), "Unknown browser");
    }
}
