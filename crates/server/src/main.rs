//! `intf` control plane binary: serves HTTP and runs maintenance commands.

use std::process::ExitCode;

use server::{
    config::{self, Config},
    framework, telemetry,
};

/// Load the config and start logging, then hand the command line to Laravel for Rust, which
/// runs one of `server::commands` on its own runtime (`serve` when none is given).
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
    match framework::configure(&cfg) {
        Ok(app) => app.run(),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
