//! Shared app state handed to every handler and command.

use std::sync::Arc;

use store::Pool;

use crate::{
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
    /// Seals secrets at rest (alert channel settings), keyed from `APP_KEY`: Laravel's format,
    /// still opening the toolkit's.
    pub sealer: Arc<crate::sealer::AppSealer>,
    /// Two-factor sign-in.
    pub two_factor: Arc<TwoFactor>,
    /// Passkey sign-in and management.
    pub passkeys: Arc<Passkeys>,
    /// Failed sign-ins (password and passkey), from `[rate_limits] login`.
    pub login_limiter: Arc<Limiter>,
    /// Wrong two-factor codes, from `[rate_limits] two_factor`.
    pub two_factor_limiter: Arc<Limiter>,
    /// Flips to true once when the process starts draining (SIGTERM): `/health/ready` turns
    /// 503 and agent sockets close so agents reconnect to the next instance.
    pub draining: Arc<tokio::sync::watch::Sender<bool>>,
}

/// The app's passkey service.
pub type Passkeys = identity::passkeys::Passkeys;

/// The app's two-factor service.
pub type TwoFactor = identity::two_factor::TwoFactor;

/// A limiter for failures that intf keys itself (login: email and IP; two-factor and
/// passkeys: user and IP), from one feature's window and max.
pub type Limiter = throttle::Limiter<throttle::SlidingWindow, throttle::MemoryStore>;

impl App {
    /// Wrap the config and database, and build the rate limiters from the config.
    pub fn new(cfg: Config, pool: Pool) -> Result<Self, AppError> {
        let limits = RateLimiter::new(&cfg.rate_limits)?;
        let sealer = Arc::new(crate::sealer::AppSealer::new(&cfg)?);
        let two_factor = Arc::new(two_factor(&cfg, &pool, &sealer)?);
        let passkeys = Arc::new(passkeys(&cfg, &pool)?);
        let limiter = |f| {
            limits.standalone(f).map(Arc::new).ok_or_else(|| AppError::Config(format!("rate_limits.{f}: missing")))
        };
        let login_limiter = limiter(crate::rate_limit::Feature::Login)?;
        let two_factor_limiter = limiter(crate::rate_limit::Feature::TwoFactor)?;
        let store = store::SqlStore::new(pool.clone());
        let agents = crate::agents::Agents::new(crate::bus::LocalBus::default(), store.clone());
        Ok(Self {
            cfg: Arc::new(cfg),
            pool,
            store,
            limits,
            agents,
            lease: crate::lease::LocalLease::default(),
            sealer,
            two_factor,
            passkeys,
            login_limiter,
            two_factor_limiter,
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

/// TOTP secrets sealed with the app's sealer (keyed from `APP_KEY`); trusted-browser cookies
/// the toolkit signed still pass.
fn two_factor(cfg: &Config, pool: &Pool, sealer: &Arc<crate::sealer::AppSealer>) -> Result<TwoFactor, AppError> {
    use configured::ExposeSecret;
    let keys = identity::legacy::Keys::parse(cfg.crypt.app_key.expose_secret())
        .ok_or_else(|| AppError::Config("crypt.app_key: not a list of base64 32-byte keys".into()))?;
    let sealer: Arc<dyn identity::Sealer> = sealer.clone();
    Ok(identity::two_factor::TwoFactor::new(pool.clone(), sealer, &cfg.app.name).legacy_cookies(keys))
}

/// Passkeys are bound to the host of `app.url`: changing it later orphans every passkey.
fn passkeys(cfg: &Config, pool: &Pool) -> Result<Passkeys, AppError> {
    identity::passkeys::Passkeys::new(pool.clone(), &cfg.app.url, &cfg.app.name)
        .map_err(|e| AppError::Config(format!("app.url (passkeys): {e}")))
}
