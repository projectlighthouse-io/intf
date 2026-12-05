//! Sign-in with GitHub or Google. Routes exist only for providers set in `[socialite]`.
//! `GET /auth/{provider}` redirects to the provider, which sends the person back to the
//! callback here.

use std::sync::Arc;

use domain::activity::SignInMethod;
use laravel::{
    auth::Auth,
    axum::{
        extract::{FromRequestParts, Query},
        http::request::Parts,
    },
    http::Redirect,
    routing::Params,
    session::Session,
    validation::InvalidInput,
};

use super::{Result, to, two_factor::Device};
use crate::{
    client_ip::Visitor,
    edge::Intf,
    guard::AuthUser,
    social::{Callback, Provider, SocialError, UnlinkError},
    sudo::RecentlyConfirmed,
    users::UserStore,
};

/// What a provider's callback request brings: the app, who is asking, the session and the
/// provider's query string.
pub struct Arrival {
    cx: Intf,
    who: Visitor,
    auth: Auth<AuthUser>,
    session: Session,
    device: Device,
    callback: Callback,
}

impl<S: Send + Sync> FromRequestParts<S> for Arrival {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let cx = Intf::from_request_parts(parts, state).await.map_err(|_| laravel::abort(503))?;
        let who = Visitor::from_request_parts(parts, state).await?;
        let auth = Auth::<AuthUser>::from_request_parts(parts, state).await?;
        let session = Session::from_request_parts(parts, state).await?;
        let Ok(device) = Device::from_request_parts(parts, state).await;
        let callback = Query::<Callback>::from_request_parts(parts, state)
            .await
            .map_or_else(|_| Callback { error: Some("malformed callback".into()), ..Callback::default() }, |q| q.0);
        Ok(Self { cx, who, auth, session, device, callback })
    }
}

/// The login page shows `message` under its email field.
fn failed(message: &str) -> Redirect {
    to("/login").with_errors(InvalidInput::new().with("email", message))
}

/// The callback for every provider. Two-factor still applies: a provider sign-in proves
/// the email, not the second factor.
pub async fn callback(provider: Arc<Provider>, arrival: Arrival) -> Result<Redirect> {
    let Arrival { cx, who, auth, session, device, callback } = arrival;
    let social = match provider.social_user(&session, callback).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "social sign-in");
            return Ok(failed("That sign-in didn't complete. Try again."));
        }
    };
    let users = UserStore { pool: cx.pool.clone() };
    let current = auth.user().await?;
    let user = match users
        .find_or_create_social(
            &social,
            current.as_ref().map(|u| &u.user),
            crate::sudo::recently_confirmed(&session),
            cx.cfg.accounts.registration_open,
        )
        .await
    {
        Ok(found) => found,
        Err(SocialError::NoEmail) => {
            return Ok(failed("That provider shares no email address. Sign in first, then connect it."));
        }
        Err(SocialError::UnverifiedEmail) => {
            return Ok(failed("That provider hasn't verified your email address. Sign in first, then connect it."));
        }
        Err(SocialError::RegistrationClosed) => {
            return Ok(failed("There's no account with that email, and sign-up is closed."));
        }
        Err(SocialError::UnverifiedAccount) => {
            return Ok(failed(
                "An account with that email hasn't been verified. Sign in with its password, verify the email, then connect.",
            ));
        }
        Err(SocialError::NeedsConfirmation) => {
            return Ok(to("/account").with_errors(
                InvalidInput::new().with("social", "Confirm your password, then connect the account again."),
            ));
        }
        Err(SocialError::Db(e)) => {
            tracing::error!(error = %e, "social sign-in");
            return Ok(failed("Something went wrong. Try again."));
        }
    };
    let (user, was_linked) = user;
    // Signed in, and the provider account was already theirs: a fresh sign-in with it proves
    // it's them, so it counts as sudo mode. Linking a new one never does (it needed sudo).
    if was_linked && current.as_ref().is_some_and(|u| u.id == user.id) {
        crate::sudo::mark_confirmed(&session);
        return Ok(to(crate::sudo::intended(&session, "/account")));
    }
    if current.as_ref().is_some_and(|u| u.id == user.id) {
        return Ok(to("/account"));
    }
    let tf = &cx.two_factor;
    match tf.enabled(user.id).await {
        Ok(true) if !super::two_factor::trusted(&cx, user.id, device.cookie.as_deref()).await.unwrap_or(false) => {
            tf.begin(&crate::web::WebSession(session), user.id, false);
            return Ok(to("/two-factor"));
        }
        Ok(_) => {}
        Err(e) => {
            tracing::error!(error = %e, "two-factor");
            return Ok(failed("Something went wrong. Try again."));
        }
    }
    let method = if social.provider == "google" { SignInMethod::Google } else { SignInMethod::Github };
    crate::activity::signed_in(&cx, user.id, &who, method).await;
    crate::guard::login(&auth, &AuthUser::from(user), false).await?;
    Ok(to(crate::sudo::intended(&session, "/")))
}

/// `DELETE /account/social/{provider}`: unlink, unless it's the last way to sign in. Sudo mode.
pub async fn unlink(
    cx: Intf,
    RecentlyConfirmed(user): RecentlyConfirmed,
    Params(provider): Params<String>,
) -> Redirect {
    let passkeys = cx.passkeys.list(user.id).await.map(|p| p.len()).unwrap_or(0);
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
    match error {
        Some(message) => to("/account").with_errors(InvalidInput::new().with("provider", message)),
        None => to("/account"),
    }
}
