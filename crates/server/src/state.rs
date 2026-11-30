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
}

impl App {
    /// Wrap the config and database, and build the rate limiters and mailer from the config.
    pub fn new(cfg: Config, db: Db<Primary>) -> Result<Self, AppError> {
        let limits = RateLimiter::new(&cfg.rate_limits)?;
        let mailer = crate::mailer::from_config(&cfg)?;
        Ok(Self {
            cfg: Arc::new(cfg),
            db,
            limits,
            mailer,
        })
    }
}
