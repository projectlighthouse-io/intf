//! `intf` control plane binary: serves HTTP and runs maintenance commands.

use std::process::ExitCode;

use server::{
    commands,
    config::{self, Config},
    database,
    error::AppError,
    routes,
    state::App,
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

    let db = database::connect(&cfg.database).await?;
    let app = App::new(cfg, db)?;

    let router = routes::build(app.clone())?;
    commands::register(&router, server::backend::Sessions::new(&app.pool)).run(app, std::env::args()).await;
    Ok(())
}
