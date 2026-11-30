//! `intf` control plane binary: serves HTTP and runs maintenance commands.

mod commands;
mod config;
mod error;
mod handlers;
mod routes;
mod state;

use db::Db;
use route::Router;
use tracing_subscriber::EnvFilter;

use crate::{
    config::Config,
    error::AppError,
    state::{App, Primary},
};

#[tokio::main]
async fn main() -> Result<(), AppError> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let cfg = Config::from_env()?;
    let db: Db<Primary> = Db::connect(&cfg.database_url).await?;
    let app = App::new(cfg, db);

    let router = routes::register(Router::new()).build(app.clone())?;
    commands::register(&router).run(app, std::env::args()).await;
    Ok(())
}
