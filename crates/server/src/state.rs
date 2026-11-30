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
    /// Per-feature rate limits.
    pub limits: RateLimiter,
    /// Outgoing mail.
    pub mailer: Arc<dyn mail::Mailer>,
    /// Two-factor sign-in.
    pub two_factor: Arc<TwoFactor>,
}

/// The app's two-factor service, on SQLite.
pub type TwoFactor = factor2::TwoFactor<factor2::SqliteStore>;

impl App {
    /// Wrap the config and database, and build the rate limiters and mailer from the config.
    pub fn new(cfg: Config, db: Db<Primary>) -> Result<Self, AppError> {
        let limits = RateLimiter::new(&cfg.rate_limits)?;
        let mailer = crate::mailer::from_config(&cfg)?;
        let two_factor = Arc::new(two_factor(&cfg, &db, &limits)?);
        Ok(Self {
            cfg: Arc::new(cfg),
            db,
            limits,
            mailer,
            two_factor,
        })
    }
}

/// TOTP secrets sealed with `crypt` (keyed from `APP_KEY`), the trusted-browser cookie
/// signed with it, wrong codes limited by `[rate_limits] two_factor` (per user and IP).
fn two_factor(cfg: &Config, db: &Db<Primary>, limits: &RateLimiter) -> Result<TwoFactor, AppError> {
    use configured::ExposeSecret;
    let keys = crypt::Keys::parse(cfg.crypt.app_key.expose_secret())
        .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
    let settings = factor2::Config {
        secure: cfg.server.secure_cookies,
        ..factor2::Config::default()
    };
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
