//! Sign-in with GitHub or Google. Routes exist only for providers set in `[socialite]`.
//! `GET /auth/{provider}` redirects to the provider, which sends the person back here.

use std::collections::BTreeMap;

use auth::{Auth, RecentlyConfirmed};
use domain::activity::{Activity, SignInMethod};
use factor2::Device;
use route::{Cx, Path, Redirect};
use session::Session;
use socialite::SocialCallback;

use crate::{
    client_ip::ClientIp,
    social::{SocialError, UnlinkError},
    state::App,
    users::{User, UserStore},
};

/// The callback for every provider. Two-factor still applies: a provider sign-in proves
/// the email, not the second factor.
pub async fn callback(
    cx: Cx<App>,
    ip: ClientIp,
    auth: Auth<User>,
    session: Session,
    device: Device,
    social: SocialCallback,
) -> Redirect {
    // The login page shows this under its email field (the Inertia error bag).
    let failed = |message: &str| {
        if let Err(e) = session.flash("errors", &BTreeMap::from([("email", message)])) {
            tracing::error!(error = %e, "flash");
        }
        Redirect::to_route("login")
    };
    let social = match social.0 {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "social sign-in");
            return failed("That sign-in didn't complete. Try again.");
        }
    };
    let users = UserStore { pool: cx.pool.clone() };
    let user = match users.find_or_create_social(&social, auth.user(), cx.cfg.accounts.registration_open).await {
        Ok(user) => user,
        Err(SocialError::NoEmail) => {
            return failed("That provider shares no email address. Sign in first, then connect it.");
        }
        Err(SocialError::UnverifiedEmail) => {
            return failed("That provider hasn't verified your email address. Sign in first, then connect it.");
        }
        Err(SocialError::RegistrationClosed) => {
            return failed("There's no account with that email, and sign-up is closed.");
        }
        Err(SocialError::Db(e)) => {
            tracing::error!(error = %e, "social sign-in");
            return failed("Something went wrong. Try again.");
        }
    };
    // Already signed in as this user: a fresh provider sign-in counts as sudo mode.
    if auth.user().is_some_and(|u| u.id == user.id) {
        if let Err(e) = auth.mark_confirmed() {
            tracing::error!(error = %e, "confirming");
        }
        return Redirect::to(auth.intended("/account"));
    }
    let tf = &cx.two_factor;
    match tf.enabled(user.id).await {
        Ok(true) if !tf.trusted(user.id, &device).await.unwrap_or(false) => {
            if let Err(e) = tf.begin(&session, user.id, false) {
                tracing::error!(error = %e, "two-factor");
                return failed("Something went wrong. Try again.");
            }
            return Redirect::to_route("two-factor.login");
        }
        Ok(_) => {}
        Err(e) => {
            tracing::error!(error = %e, "two-factor");
            return failed("Something went wrong. Try again.");
        }
    }
    let method = if social.provider == "google" { SignInMethod::Google } else { SignInMethod::Github };
    crate::activity::account(&cx, user.id, Some(ip), Activity::SignedIn { method }).await;
    auth.login(&user);
    Redirect::to(auth.intended("/"))
}

/// `DELETE /account/social/{provider}`: unlink, unless it's the last way to sign in. Sudo mode.
pub async fn unlink(
    cx: Cx<App>,
    user: RecentlyConfirmed<User>,
    session: Session,
    Path(provider): Path<String>,
) -> Redirect {
    let passkeys = cx.passkeys.passkeys(user.id).await.map(|p| p.len()).unwrap_or(0);
    let users = UserStore { pool: cx.pool.clone() };
    let error = match users.unlink_social(&user, &provider, passkeys).await {
        Ok(()) => None,
        Err(UnlinkError::NotLinked) => Some("That provider isn't connected."),
        Err(UnlinkError::LastSignIn) => Some("It's your only way to sign in. Set a password or add a passkey first."),
        Err(UnlinkError::Db(e)) => {
            tracing::error!(error = %e, "unlink");
            Some("Something went wrong. Try again.")
        }
    };
    if let Some(message) = error
        && let Err(e) = session.flash("errors", &BTreeMap::from([("provider", message)]))
    {
        tracing::error!(error = %e, "flash");
    }
    Redirect::to_route("account")
}
