//! `intf` control plane binary: serves HTTP and runs maintenance commands.

use std::process::ExitCode;

use server::{
    commands,
    config::{self, Config},
    telemetry,
};

/// Load the config and start logging, then hand the command line to Laravel for Rust, which
/// runs one of [`commands`] on its own runtime (`serve` when none is given).
fn main() -> ExitCode {
    let cfg = match Config::load(config::DIR).map(|l| l.value) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = telemetry::init(&cfg.logging) {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    // Laravel reads only APP_ENV for now: see `serve::laravel`.
    let env = std::env::var("APP_ENV").ok().map(|v| ("APP_ENV", v));
    laravel::Application::configure()
        .replace_env(laravel::config::Env::from_iter(env))
        .with_commands(|c, _| commands::register(c))
        .run()
}
