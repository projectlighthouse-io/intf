use std::sync::Arc;

use db::Db;

use crate::config::Config;

db::handle!(pub Primary: Sqlite);

/// Everything a handler or command needs. Cheap to clone.
#[derive(Clone)]
pub struct App {
    pub cfg: Arc<Config>,
    pub db: Db<Primary>,
}

impl App {
    pub fn new(cfg: Config, db: Db<Primary>) -> Self {
        Self { cfg: Arc::new(cfg), db }
    }
}
