//! The account page and what hangs off it: profile, password, sudo mode, sessions.

use domain::{
    activity::Activity,
    time::{Rfc3339, Timestamp},
};
use laravel::{
    auth::{Auth, Authenticated},
    http::{IntoResponse, Redirect, Response},
    inertia,
    routing::Params,
    session::Session,
    validation::Valid,
};
use serde::Serialize;

use super::{
    Result,
    accounts::{flash, send_verification_link, users, verify_failed},
    invalid, server_error, to,
};
use crate::{
    client_ip::ClientIp,
    current_team::MaybeTeam,
    edge::Intf,
    guard::AuthUser,
    requests::accounts::{ChangePassword, ConfirmPassword, UpdateProfile},
    sudo::RecentlyConfirmed,
};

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
    uuid: uuid::Uuid,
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
    cx: Intf,
    Authenticated(user): Authenticated<AuthUser>,
    MaybeTeam(current): MaybeTeam,
    session: Session,
) -> Result<inertia::Page> {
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
    let current = session.get::<String>(crate::session_store::PUBLIC_ID).and_then(|id| id.parse::<uuid::Uuid>().ok());
    let devices = crate::sessions::list(&cx.pool, user.id).await.map_err(server_error)?;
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
        .list(user.id)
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
            created_token: session.get(super::api_tokens::CREATED),
            status: session.get(super::accounts::STATUS),
        },
    ))
}

/// `PATCH /account`. Needs sudo mode: an address change hands over the account. A new
/// address gets a verification link and replaces the old one once opened.
pub async fn update(
    cx: Intf,
    RecentlyConfirmed(user): RecentlyConfirmed,
    session: Session,
    input: Valid<UpdateProfile>,
) -> Result<Redirect> {
    let users = users(&cx);
    users.set_name(user.id, input.name.trim()).await.map_err(server_error)?;
    let email = input.email.trim();
    if !email.eq_ignore_ascii_case(&user.email) {
        let token = users.verification_token(&user, Some(email)).await.map_err(verify_failed)?;
        send_verification_link(&cx, email, &token).await;
        flash(&session, &format!("We sent a link to {email}. Your address changes once you open it."));
    }
    Ok(to("/account"))
}

/// Props for `account/password` (page built in floor 6).
#[derive(Serialize)]
pub struct PasswordPage {
    /// `false` for passkey- or provider-only accounts: set one with "forgot password".
    has_password: bool,
    min_password_length: usize,
}

/// `GET /account/password`.
pub async fn password_page(cx: Intf, Authenticated(user): Authenticated<AuthUser>) -> inertia::Page {
    inertia::render(
        "account/password",
        PasswordPage {
            has_password: user.password_hash.is_some(),
            min_password_length: cx.cfg.accounts.min_password_length,
        },
    )
}

/// `POST /account/password`. The session gets a new id, other sessions end and "remember me"
/// stops working everywhere; this browser stays signed in.
pub async fn change_password(
    cx: Intf,
    ip: ClientIp,
    Authenticated(user): Authenticated<AuthUser>,
    auth: Auth<AuthUser>,
    session: Session,
    input: Valid<ChangePassword>,
) -> Result<Response> {
    cx.cfg.accounts.check_password(&input.password).map_err(|m| invalid("password", m))?;
    let Some(hash) = user.password_hash.clone() else {
        return Err(invalid("current_password", "This account has no password yet. Use “Forgot password” to set one."));
    };
    if !password_matches(&cx, user.id, &ip, "current_password", &input.current_password, &hash).await? {
        return Err(invalid("current_password", "That's not your current password."));
    }
    let users = users(&cx);
    let new = laravel::hash::make(input.password.as_str()).await?;
    users.store_password_hash(user.id, new.as_str()).await.map_err(server_error)?;
    users.forget_remember_token(user.id).await.map_err(server_error)?;
    users.password_changed(user.id, Timestamp::now().secs()).await.map_err(server_error)?;
    let keep = session.get::<String>(crate::session_store::PUBLIC_ID).and_then(|id| id.parse().ok());
    crate::sessions::end_others(&cx.pool, user.id, keep).await.map_err(server_error)?;
    // A new session id, with the new password's fingerprint: this browser stays in.
    let fresh = users.by_id(user.id).await.map_err(server_error)?.ok_or_else(super::not_found)?;
    crate::guard::login(&auth, &AuthUser::from(fresh), false).await?;
    crate::activity::account(&cx, user.id, Some(ip), Activity::PasswordChanged).await;
    flash(&session, "Password changed.");
    Ok(to("/account").into_response().without_cookie(crate::guard::REMEMBER_COOKIE))
}

/// Check a signed-in user's password, limited like sign-in (`[rate_limits] login`): a stolen
/// session mustn't be able to guess its way into sudo mode or a new password. One key for
/// both routes that ask, so switching between them doesn't double the guesses.
async fn password_matches(
    cx: &Intf,
    user: i64,
    ip: &ClientIp,
    field: &'static str,
    password: &str,
    hash: &str,
) -> Result<bool> {
    let key = format!("confirm:{user}|{}", ip.0);
    let check = cx.login_limiter.check(&key).await.map_err(server_error)?;
    if !check.allowed {
        return Err(invalid(
            field,
            format!("Too many attempts. Try again in {} seconds.", check.retry_after.as_secs().max(1)),
        ));
    }
    let ok = matches!(crate::passwords::check(password, hash).await, crate::passwords::Check::Match { .. });
    if ok {
        cx.login_limiter.clear(&key).await.map_err(server_error)?;
    } else {
        cx.login_limiter.hit(&key).await.map_err(server_error)?;
    }
    Ok(ok)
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
pub async fn confirm_page(Authenticated(user): Authenticated<AuthUser>) -> inertia::Page {
    inertia::render(
        "auth/confirm-password",
        ConfirmPage { email: user.email.clone(), has_password: user.password_hash.is_some() },
    )
}

/// `POST /account/confirm-password`.
pub async fn confirm(
    cx: Intf,
    ip: ClientIp,
    Authenticated(user): Authenticated<AuthUser>,
    session: Session,
    input: Valid<ConfirmPassword>,
) -> Result<Redirect> {
    let ok = match &user.password_hash {
        Some(hash) => password_matches(&cx, user.id, &ip, "password", &input.password, hash).await?,
        None => false,
    };
    if !ok {
        return Err(invalid("password", "That's not your password."));
    }
    crate::sudo::mark_confirmed(&session);
    Ok(to(crate::sudo::intended(&session, "/account")))
}

/// `DELETE /account/sessions/{session}`: sign one browser out. Sudo mode, so a stolen
/// session can't lock the owner out.
pub async fn end_session(
    cx: Intf,
    RecentlyConfirmed(user): RecentlyConfirmed,
    Params(id): Params<uuid::Uuid>,
) -> Result<Redirect> {
    match crate::sessions::end(&cx.pool, user.id, id).await.map_err(server_error)? {
        true => Ok(to("/account")),
        false => Err(super::not_found()),
    }
}

/// `DELETE /account/sessions`: sign out everywhere else.
pub async fn end_other_sessions(
    cx: Intf,
    RecentlyConfirmed(user): RecentlyConfirmed,
    session: Session,
) -> Result<Redirect> {
    let keep = session.get::<String>(crate::session_store::PUBLIC_ID).and_then(|id| id.parse().ok());
    crate::sessions::end_others(&cx.pool, user.id, keep).await.map_err(server_error)?;
    Ok(to("/account"))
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
