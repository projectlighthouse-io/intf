//! Shared app state handed to every handler and command.

use std::sync::Arc;

use db::Db;

use crate::{config::Config, error::AppError, rate_limit::RateLimiter};

mod handle {
    // `db::handle!` takes no attributes, so its struct cannot carry a doc comment.
    #![allow(missing_docs)]
    db::handle!(pub Primary: Sqlite);
}

/// Handle type for the main SQLite database: `Db<Primary>`.
pub use handle::Primary;

/// Everything a handler or command needs. Cheap to clone.
#[derive(Clone)]
pub struct App {
    /// Loaded config.
    pub cfg: Arc<Config>,
    /// The SQLite database.
    pub db: Db<Primary>,
    /// intf's own tables (pools, machines, activity, ...).
    pub store: store::SqliteStore,
    /// Per-feature rate limits.
    pub limits: RateLimiter,
    /// Connected agents.
    pub agents: crate::agents::Agents,
    /// Outgoing mail.
    pub mailer: Arc<dyn mail::Mailer>,
    /// Two-factor sign-in.
    pub two_factor: Arc<TwoFactor>,
    /// Passkey sign-in and management.
    pub passkeys: Arc<Passkeys>,
    /// Flips to true once when the process starts draining (SIGTERM): `/health/ready` turns
    /// 503 and agent sockets close so agents reconnect to the next instance.
    pub draining: Arc<tokio::sync::watch::Sender<bool>>,
}

/// The app's passkey service, on SQLite.
pub type Passkeys = passkeys::Passkeys<passkeys::SqliteStore>;

/// The app's two-factor service, on SQLite.
pub type TwoFactor = factor2::TwoFactor<factor2::SqliteStore>;

impl App {
    /// Wrap the config and database, and build the rate limiters and mailer from the config.
    pub fn new(cfg: Config, db: Db<Primary>) -> Result<Self, AppError> {
        let limits = RateLimiter::new(&cfg.rate_limits)?;
        let mailer = crate::mailer::from_config(&cfg)?;
        let two_factor = Arc::new(two_factor(&cfg, &db, &limits)?);
        let passkeys = Arc::new(passkeys(&cfg, &db, &limits)?);
        let store = store::SqliteStore::new(db.pool().clone());
        Ok(Self {
            cfg: Arc::new(cfg),
            db,
            store,
            limits,
            agents: crate::agents::Agents::default(),
            mailer,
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

/// TOTP secrets sealed with `crypt` (keyed from `APP_KEY`), the trusted-browser cookie
/// signed with it, wrong codes limited by `[rate_limits] two_factor` (per user and IP).
fn two_factor(cfg: &Config, db: &Db<Primary>, limits: &RateLimiter) -> Result<TwoFactor, AppError> {
    use configured::ExposeSecret;
    let keys = crypt::Keys::parse(cfg.crypt.app_key.expose_secret())
        .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
    let settings = factor2::Config { secure: cfg.server.secure_cookies, ..factor2::Config::default() };
    let mut tf = factor2::TwoFactor::new(
        factor2::SqliteStore::new(db.pool().clone()),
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
fn passkeys(cfg: &Config, db: &Db<Primary>, limits: &RateLimiter) -> Result<Passkeys, AppError> {
    let mut pk = passkeys::Passkeys::new(passkeys::SqliteStore::new(db.pool().clone()), &cfg.app.url, &cfg.app.name)
        .map_err(|e| AppError::Config(format!("app.url (passkeys): {e}")))?;
    if let Some(limiter) = limits.standalone(crate::rate_limit::Feature::Login) {
        pk = pk.throttle(Arc::new(limiter));
    }
    Ok(pk)
}
