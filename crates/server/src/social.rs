//! Sign-in with GitHub or Google: the OAuth flow (ported from the toolkit's `socialite`, same
//! endpoints, `state` and PKCE in the session) and how a provider user becomes an intf user
//! (adapted from `art publish socialite`).
//!
//! An account already linked to the provider account signs in; a signed-in user gets it
//! linked; otherwise the same *verified* email is the same account; otherwise a new
//! account (without a password) is made, but only while sign-up is open.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use configured::{ExposeSecret, SecretString};
use domain::ids::UserUuid;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::users::{User, UserStore};

/// One provider's credentials, `[socialite.github]` or `[socialite.google]`. Unknown keys are
/// an error:
///
/// ```toml
/// [socialite.github]
/// client_id = "required_env(GITHUB_CLIENT_ID)"
/// client_secret = "required_secret_env(GITHUB_CLIENT_SECRET)"
/// redirect_url = "https://example.com/auth/github/callback"
/// scopes = ["read:user", "user:email"]   # optional: the provider's defaults
/// ```
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    /// The OAuth app's id.
    pub client_id: String,
    /// The OAuth app's secret.
    pub client_secret: SecretString,
    /// Where the provider sends the person back: `{app.url}/auth/{provider}/callback`.
    pub redirect_url: String,
    /// Scopes; `None` for the provider's defaults.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    /// Not taken by GitHub or Google; set, it's an error.
    #[serde(default)]
    pub base_url: Option<String>,
}

fn absolute_http(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| r.split(['/', '?', '#']).next().is_some_and(|host| !host.is_empty()))
}

impl ProviderConfig {
    /// Empty credentials, a redirect URL that isn't absolute `http(s)`, an empty scope or a
    /// `base_url` (neither provider takes one).
    ///
    /// # Errors
    /// What's wrong.
    pub fn check(&self) -> Result<(), String> {
        if self.client_id.trim().is_empty() {
            return Err("client_id is empty".into());
        }
        if self.client_secret.expose_secret().trim().is_empty() {
            return Err("client_secret is empty".into());
        }
        if !absolute_http(&self.redirect_url) {
            return Err("redirect_url must be an absolute http(s) URL".into());
        }
        if self.scopes.as_ref().is_some_and(|s| s.iter().any(|s| s.trim().is_empty())) {
            return Err("scopes must not contain an empty scope".into());
        }
        if self.base_url.as_deref().is_some_and(|b| !b.is_empty()) {
            return Err("this provider does not take base_url".into());
        }
        Ok(())
    }
}

/// Any provider's user, in one shape.
#[derive(Debug, Clone)]
pub struct SocialUser {
    /// `"github"` or `"google"`.
    pub provider: &'static str,
    /// The provider's stable id for this user.
    pub id: String,
    /// Display name.
    pub name: Option<String>,
    /// The handle on the provider (GitHub login); `None` for Google.
    pub username: Option<String>,
    /// Email, if shared.
    pub email: Option<String>,
    /// Whether the provider vouches for `email`; `None` when it doesn't say.
    pub email_verified: Option<bool>,
    /// Avatar URL.
    pub avatar: Option<String>,
    /// Access token.
    pub token: String,
    /// Refresh token, when the provider gave one.
    pub refresh_token: Option<String>,
}

/// Why a provider sign-in didn't complete.
#[derive(Debug, thiserror::Error)]
pub enum OAuthError {
    /// `state` missing or not the one this session issued: a forged or replayed callback.
    #[error("oauth state mismatch")]
    State,
    /// The user declined, or the provider reported an error.
    #[error("oauth denied: {0}")]
    Denied(String),
    /// Talking to the provider failed.
    #[error("oauth request failed: {0}")]
    Http(String),
}

impl From<reqwest::Error> for OAuthError {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.to_string())
    }
}

/// The query string the provider redirects back with.
#[derive(Debug, Default, Deserialize)]
pub struct Callback {
    /// The code to trade for a token.
    pub code: Option<String>,
    /// What [`Provider::authorize_url`] sent.
    pub state: Option<String>,
    /// Set when the user declined.
    pub error: Option<String>,
}

/// Where a provider's user comes from.
#[derive(Debug, Clone)]
enum Api {
    /// `GET {0}/user` and `{0}/user/emails`.
    GitHub(String),
    /// `GET {0}` (OpenID Connect userinfo).
    Google(String),
}

/// A configured provider: credentials, endpoints and scopes.
#[derive(Debug, Clone)]
pub struct Provider {
    name: &'static str,
    client_id: String,
    client_secret: String,
    redirect_url: String,
    scopes: Vec<String>,
    authorize_url: String,
    token_url: String,
    api: Api,
    http: reqwest::Client,
}

impl Provider {
    fn new(name: &'static str, cfg: &ProviderConfig, scopes: &[&str], endpoints: (&str, &str), api: Api) -> Self {
        Self {
            name,
            client_id: cfg.client_id.clone(),
            client_secret: cfg.client_secret.expose_secret().to_owned(),
            redirect_url: cfg.redirect_url.clone(),
            scopes: cfg.scopes.clone().unwrap_or_else(|| scopes.iter().map(|s| (*s).to_owned()).collect()),
            authorize_url: endpoints.0.to_owned(),
            token_url: endpoints.1.to_owned(),
            api,
            http: reqwest::Client::builder().user_agent("socialite").build().unwrap_or_default(),
        }
    }

    /// GitHub. Without configured scopes it asks for `read:user` and `user:email`: without
    /// `user:email` GitHub won't say whether the email is verified, and an unverified email
    /// can't sign anyone in.
    pub fn github(cfg: &ProviderConfig) -> Self {
        Self::new(
            "github",
            cfg,
            &["read:user", "user:email"],
            ("https://github.com/login/oauth/authorize", "https://github.com/login/oauth/access_token"),
            Api::GitHub("https://api.github.com".into()),
        )
    }

    /// Google (OpenID Connect): `openid email profile`, the user from the userinfo endpoint.
    pub fn google(cfg: &ProviderConfig) -> Self {
        Self::new(
            "google",
            cfg,
            &["openid", "email", "profile"],
            ("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token"),
            Api::Google("https://openidconnect.googleapis.com/v1/userinfo".into()),
        )
    }

    /// `"github"` or `"google"`: the route segment and [`SocialUser::provider`].
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Where to send the person. Stores a fresh `state` and PKCE verifier in the session.
    pub fn authorize_url(&self, session: &laravel::session::Session) -> String {
        let (state, verifier) = (random(), random());
        session.put(&key("state", self.name), &state);
        session.put(&key("pkce", self.name), &verifier);
        let params = [
            ("client_id", self.client_id.clone()),
            ("response_type", "code".to_owned()),
            ("redirect_uri", self.redirect_url.clone()),
            ("scope", self.scopes.join(" ")),
            ("code_challenge", URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))),
            ("code_challenge_method", "S256".to_owned()),
            ("state", state),
        ];
        reqwest::Url::parse_with_params(&self.authorize_url, &params)
            .map_or_else(|_| self.authorize_url.clone(), String::from)
    }

    /// Finish the sign-in: check `state` (once, whatever the outcome), trade the code (with the
    /// PKCE verifier) for a token, fetch the user.
    ///
    /// # Errors
    /// A forged or replayed callback, a declined sign-in, or the provider failing.
    pub async fn social_user(
        &self,
        session: &laravel::session::Session,
        cb: Callback,
    ) -> Result<SocialUser, OAuthError> {
        let expected: Option<String> = session.pull(&key("state", self.name));
        let verifier: Option<String> = session.pull(&key("pkce", self.name));
        match (expected, &cb.state) {
            (Some(e), Some(got)) if constant_time_eq(e.as_bytes(), got.as_bytes()) => {}
            _ => return Err(OAuthError::State),
        }
        if let Some(e) = cb.error {
            return Err(OAuthError::Denied(e));
        }
        let code = cb.code.ok_or_else(|| OAuthError::Denied("no code".into()))?;
        let token = self.exchange(&code, verifier.as_deref()).await?;
        match &self.api {
            Api::GitHub(api) => self.github_user(api, token).await,
            Api::Google(userinfo) => self.google_user(userinfo, token).await,
        }
    }

    async fn exchange(&self, code: &str, verifier: Option<&str>) -> Result<Token, OAuthError> {
        #[derive(Deserialize)]
        struct Raw {
            access_token: Option<String>,
            refresh_token: Option<String>,
            error: Option<String>,
        }
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("client_id", self.client_id.as_str()),
            ("code", code),
            ("redirect_uri", &self.redirect_url),
            ("client_secret", &self.client_secret),
        ];
        if let Some(v) = verifier {
            form.push(("code_verifier", v));
        }
        let res = self.http.post(&self.token_url).header("accept", "application/json").form(&form).send().await?;
        let raw: Raw = json(res.error_for_status()?).await?;
        match raw {
            Raw { access_token: Some(access_token), refresh_token, .. } => Ok(Token { access_token, refresh_token }),
            Raw { error, .. } => Err(OAuthError::Denied(error.unwrap_or_else(|| "no access token".into()))),
        }
    }

    async fn github_user(&self, api: &str, token: Token) -> Result<SocialUser, OAuthError> {
        #[derive(Deserialize)]
        struct GitHubUser {
            id: u64,
            login: String,
            name: Option<String>,
            email: Option<String>,
            avatar_url: Option<String>,
        }
        #[derive(Deserialize)]
        struct Email {
            email: String,
            primary: bool,
            verified: bool,
        }
        let user = self
            .http
            .get(format!("{api}/user"))
            .bearer_auth(&token.access_token)
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "socialite")
            .send()
            .await?;
        let user: GitHubUser = json(user.error_for_status()?).await?;
        let (mut email, mut email_verified) = (user.email, None);
        // Needs the `user:email` scope; without it GitHub answers 403/404 and the profile
        // email stays, unverified-unknown.
        let emails = self
            .http
            .get(format!("{api}/user/emails"))
            .bearer_auth(&token.access_token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        if emails.status().is_success() {
            let emails: Vec<Email> = json(emails).await?;
            match emails.into_iter().find(|e| e.primary && e.verified) {
                Some(e) => (email, email_verified) = (Some(e.email), Some(true)),
                None => email_verified = Some(false),
            }
        }
        Ok(SocialUser {
            provider: "github",
            id: user.id.to_string(),
            name: user.name.or_else(|| Some(user.login.clone())),
            username: Some(user.login),
            email,
            email_verified,
            avatar: user.avatar_url,
            token: token.access_token,
            refresh_token: None,
        })
    }

    async fn google_user(&self, userinfo: &str, token: Token) -> Result<SocialUser, OAuthError> {
        #[derive(Deserialize)]
        struct GoogleUser {
            sub: String,
            email: Option<String>,
            #[serde(default)]
            email_verified: bool,
            name: Option<String>,
            picture: Option<String>,
        }
        let res = self.http.get(userinfo).bearer_auth(&token.access_token).send().await?;
        let user: GoogleUser = json(res.error_for_status()?).await?;
        Ok(SocialUser {
            provider: "google",
            id: user.sub,
            name: user.name,
            username: None,
            email: user.email,
            email_verified: Some(user.email_verified),
            avatar: user.picture,
            token: token.access_token,
            refresh_token: token.refresh_token,
        })
    }
}

/// What the token endpoint returned.
struct Token {
    access_token: String,
    refresh_token: Option<String>,
}

async fn json<T: serde::de::DeserializeOwned>(res: reqwest::Response) -> Result<T, OAuthError> {
    let bytes = res.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|e| OAuthError::Http(e.to_string()))
}

fn key(kind: &str, provider: &str) -> String {
    format!("_oauth_{kind}:{provider}")
}

fn random() -> String {
    let mut b = [0u8; 32];
    // No secure fallback exists: a guessable state or PKCE verifier must not be issued.
    #[allow(clippy::expect_used, reason = "the OS random source failed; there is no safe fallback")]
    getrandom::fill(&mut b).expect("OS random source");
    URL_SAFE_NO_PAD.encode(b)
}

/// Equal bytes, in time that depends only on the lengths.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Every column `User` reads, prefixed for the join.
const USER: &str = "u.id, u.uuid, u.name, u.email, u.password_hash, u.remember_token, u.email_verified_at, \
                    u.password_changed_at";

/// Why a provider sign-in produced no user.
#[derive(Debug)]
pub enum SocialError {
    /// The provider shares no email: sign in first, then connect it.
    NoEmail,
    /// The provider doesn't vouch for the email, so it proves nothing about who this is.
    UnverifiedEmail,
    /// No account has this email and sign-up is closed.
    RegistrationClosed,
    /// An account has this email but never verified it: whoever made it may not own the
    /// address, so a provider sign-in must not join it.
    UnverifiedAccount,
    /// Signed in, and the provider account isn't linked to anyone: linking one needs a
    /// recent password (or passkey) confirmation, or a stolen session could add its own.
    NeedsConfirmation,
    /// The database failed.
    Db(sqlx::Error),
}

impl From<sqlx::Error> for SocialError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

/// Why unlinking a provider was refused.
#[derive(Debug)]
pub enum UnlinkError {
    /// Not linked to this user.
    NotLinked,
    /// No password, no passkey and no other provider: unlinking would lock them out.
    LastSignIn,
    /// The database failed.
    Db(sqlx::Error),
}

impl From<sqlx::Error> for UnlinkError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

fn now() -> i64 {
    domain::time::Timestamp::now().secs()
}

impl UserStore {
    /// The user linked to this provider account.
    pub async fn by_social(&self, provider: &str, provider_id: &str) -> Result<Option<User>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {USER} \
             FROM users u \
             JOIN social_accounts s ON s.user_id = u.id \
             WHERE s.provider = $1 AND s.provider_id = $2"
            )))
            .bind(provider)
            .bind(provider_id)
            .fetch_optional(p)
            .await
        })
    }

    async fn link_social(&self, user_id: i64, social: &SocialUser) -> Result<(), sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query(
            "INSERT INTO social_accounts (user_id, provider, provider_id, email, username, avatar_url, last_used_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(user_id)
        .bind(social.provider)
        .bind(&social.id)
        .bind(social.email.as_deref())
        .bind(social.username.as_deref())
        .bind(social.avatar.as_deref())
        .bind(now())
        .execute(p)
        .await?;
            Ok(())
        })
    }

    /// Each sign-in refreshes what the provider reports.
    async fn touch_social(&self, social: &SocialUser) -> Result<(), sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query(
                "UPDATE social_accounts \
             SET email = $1, username = $2, avatar_url = $3, last_used_at = $4 \
             WHERE provider = $5 AND provider_id = $6",
            )
            .bind(social.email.as_deref())
            .bind(social.username.as_deref())
            .bind(social.avatar.as_deref())
            .bind(now())
            .bind(social.provider)
            .bind(&social.id)
            .execute(p)
            .await?;
            Ok(())
        })
    }

    /// The providers linked to a user.
    pub async fn social_providers(&self, user_id: i64) -> Result<Vec<String>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT provider FROM social_accounts WHERE user_id = $1 ORDER BY provider")
                .bind(user_id)
                .fetch_all(p)
                .await
        })
    }

    /// Unlink `provider`, unless it's the user's last way in. `passkeys` is how many
    /// passkeys they have.
    pub async fn unlink_social(&self, user: &User, provider: &str, passkeys: usize) -> Result<(), UnlinkError> {
        store::run!(&self.pool, |p| {
            let linked = self.social_providers(user.id).await?;
            if !linked.iter().any(|p| p == provider) {
                return Err(UnlinkError::NotLinked);
            }
            if user.password_hash.is_none() && passkeys == 0 && linked.len() == 1 {
                return Err(UnlinkError::LastSignIn);
            }
            sqlx::query("DELETE FROM social_accounts WHERE user_id = $1 AND provider = $2")
                .bind(user.id)
                .bind(provider)
                .execute(p)
                .await?;
            Ok(())
        })
    }

    /// The account for `social`, linking or creating it as the module docs say.
    /// `current` is the signed-in user; `confirmed`: they confirmed recently (sudo mode), which
    /// linking a new provider to them needs; `open` is `[accounts] registration_open`. The
    /// flag returned is whether the provider account was already linked to the user.
    pub async fn find_or_create_social(
        &self,
        social: &SocialUser,
        current: Option<&User>,
        confirmed: bool,
        open: bool,
    ) -> Result<(User, bool), SocialError> {
        if let Some(user) = self.by_social(social.provider, &social.id).await? {
            self.touch_social(social).await?;
            return Ok((user, true));
        }
        if let Some(user) = current {
            if !confirmed {
                return Err(SocialError::NeedsConfirmation);
            }
            self.link_social(user.id, social).await?;
            return Ok((user.clone(), false));
        }
        let email = social.email.as_deref().ok_or(SocialError::NoEmail)?;
        // An email only identifies someone when the provider verified it: otherwise anyone
        // could claim your address there and sign in as you here.
        if social.email_verified != Some(true) {
            return Err(SocialError::UnverifiedEmail);
        }
        let user = match self.by_email(email).await? {
            Some(user) if user.email_verified_at.is_none() => return Err(SocialError::UnverifiedAccount),
            Some(user) => user,
            None => self
                .create_social_if(social.name.as_deref().unwrap_or(email), email, open)
                .await?
                .ok_or(SocialError::RegistrationClosed)?,
        };
        self.link_social(user.id, social).await?;
        Ok((user, false))
    }

    /// A passwordless account with an already verified address, under the same rule as
    /// sign-up: only while open or before the first account.
    async fn create_social_if(&self, name: &str, email: &str, open: bool) -> Result<Option<User>, sqlx::Error> {
        store::run!(&self.pool, |p| {
            sqlx::query_as(
                "INSERT INTO users (uuid, name, email, email_verified_at) SELECT $1, $2, $3, $4 \
             WHERE $5 OR NOT EXISTS (SELECT 1 FROM users) \
             RETURNING id, uuid, name, email, password_hash, remember_token, email_verified_at, password_changed_at",
            )
            .bind(UserUuid::new())
            .bind(name)
            .bind(email)
            .bind(now())
            .bind(open)
            .fetch_optional(p)
            .await
        })
    }
}
