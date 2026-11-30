//! Shared app state handed to every handler and command.

use std::sync::Arc;

use db::Db;

use crate::config::Config;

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
}

impl App {
    /// Wrap the config and database.
    pub fn new(cfg: Config, db: Db<Primary>) -> Self {
        Self { cfg: Arc::new(cfg), db }
    }
}
