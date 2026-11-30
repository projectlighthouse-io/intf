//! `intf` control plane binary: serves HTTP and runs maintenance commands.

use std::process::ExitCode;

use db::Db;
use route::Router;
use server::{
    commands,
    config::{self, Config},
    error::AppError,
    routes,
    state::{App, Primary},
    telemetry,
};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), AppError> {
    let cfg = Config::load(config::DIR)?.value;
    telemetry::init(&cfg.logging)?;

    let db: Db<Primary> = Db::connect(&cfg.database.url).await?;
    let app = App::new(cfg, db);

    let router = routes::register(Router::new()).build(app.clone())?;
    commands::register(&router).run(app, std::env::args()).await;
    Ok(())
}
