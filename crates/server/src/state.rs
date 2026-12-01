//! Shared app state handed to every handler and command.

use std::sync::Arc;

use store::Pool;

use crate::{
    backend::{PasskeyStore, TwoFactorStore},
    config::Config,
    error::AppError,
    rate_limit::RateLimiter,
};

/// Everything a handler or command needs. Cheap to clone.
#[derive(Clone)]
pub struct App {
    /// Loaded config.
    pub cfg: Arc<Config>,
    /// The database: SQLite or Postgres, as `DATABASE_URL` says.
    pub pool: Pool,
    /// intf's own tables (pools, machines, activity, ...).
    pub store: store::SqlStore,
    /// Per-feature rate limits.
    pub limits: RateLimiter,
    /// Connected agents.
    pub agents: crate::agents::Agents,
    /// Who runs each background job.
    pub lease: crate::lease::LocalLease,
    /// Outgoing mail.
    pub mailer: Arc<dyn mail::Mailer>,
    /// Seals secrets at rest (alert channel settings), keyed from `APP_KEY`.
    pub crypt: Arc<crypt::Encrypter>,
    /// Two-factor sign-in.
    pub two_factor: Arc<TwoFactor>,
    /// Passkey sign-in and management.
    pub passkeys: Arc<Passkeys>,
    /// Flips to true once when the process starts draining (SIGTERM): `/health/ready` turns
    /// 503 and agent sockets close so agents reconnect to the next instance.
    pub draining: Arc<tokio::sync::watch::Sender<bool>>,
}

/// The app's passkey service.
pub type Passkeys = passkeys::Passkeys<PasskeyStore>;

/// The app's two-factor service.
pub type TwoFactor = factor2::TwoFactor<TwoFactorStore>;

impl App {
    /// Wrap the config and database, and build the rate limiters and mailer from the config.
    pub fn new(cfg: Config, pool: Pool) -> Result<Self, AppError> {
        let limits = RateLimiter::new(&cfg.rate_limits)?;
        let mailer = crate::mailer::from_config(&cfg)?;
        let crypt = Arc::new(encrypter(&cfg)?);
        let two_factor = Arc::new(two_factor(&cfg, &pool, &limits)?);
        let passkeys = Arc::new(passkeys(&cfg, &pool, &limits)?);
        let store = store::SqlStore::new(pool.clone());
        let agents = crate::agents::Agents::new(crate::bus::LocalBus::default(), store.clone());
        Ok(Self {
            cfg: Arc::new(cfg),
            pool,
            store,
            limits,
            agents,
            lease: crate::lease::LocalLease::default(),
            mailer,
            crypt,
            two_factor,
            passkeys,
            draining: Arc::new(tokio::sync::watch::channel(false).0),
        })
    }

    /// Start draining: not ready any more, agents told to go.
    pub fn drain(&self) {
        self.draining.send_replace(true);
    }

    /// Whether the process is draining.
    pub fn is_draining(&self) -> bool {
        *self.draining.borrow()
    }
}

/// The encrypter `APP_KEY` keys.
fn encrypter(cfg: &Config) -> Result<crypt::Encrypter, AppError> {
    use configured::ExposeSecret;
    let keys = crypt::Keys::parse(cfg.crypt.app_key.expose_secret())
        .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
    Ok(crypt::Encrypter::new(keys))
}

/// TOTP secrets sealed with `crypt` (keyed from `APP_KEY`), the trusted-browser cookie
/// signed with it, wrong codes limited by `[rate_limits] two_factor` (per user and IP).
fn two_factor(cfg: &Config, pool: &Pool, limits: &RateLimiter) -> Result<TwoFactor, AppError> {
    use configured::ExposeSecret;
    let keys = crypt::Keys::parse(cfg.crypt.app_key.expose_secret())
        .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
    let settings = factor2::Config { secure: cfg.server.secure_cookies, ..factor2::Config::default() };
    let mut tf = factor2::TwoFactor::new(
        TwoFactorStore::new(pool),
        crypt::Encrypter::new(keys),
        cfg.cookie_codec()?,
        &cfg.app.name,
    )
    .config(settings)
    .map_err(|e| AppError::Config(e.to_string()))?;
    if let Some(limiter) = limits.standalone(crate::rate_limit::Feature::TwoFactor) {
        tf = tf.throttle(Arc::new(limiter));
    }
    Ok(tf)
}

/// Passkeys are bound to the host of `app.url`: changing it later orphans every passkey.
/// Failed passkey sign-ins and second factors are limited by `[rate_limits] login`.
fn passkeys(cfg: &Config, pool: &Pool, limits: &RateLimiter) -> Result<Passkeys, AppError> {
    let mut pk = passkeys::Passkeys::new(PasskeyStore::new(pool), &cfg.app.url, &cfg.app.name)
        .map_err(|e| AppError::Config(format!("app.url (passkeys): {e}")))?;
    if let Some(limiter) = limits.standalone(crate::rate_limit::Feature::Login) {
        pk = pk.throttle(Arc::new(limiter));
    }
    Ok(pk)
}
