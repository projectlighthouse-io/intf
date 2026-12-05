//! Logging and tracing setup.

use std::io::IsTerminal;

use tracing_subscriber::EnvFilter;

use crate::{
    config::{LogFormat, LoggingConfig},
    error::AppError,
};

/// Install the global `tracing` subscriber. Call once, before anything logs.
pub fn init(cfg: &LoggingConfig) -> Result<(), AppError> {
    let filter = EnvFilter::try_new(&cfg.filter).map_err(|e| AppError::Config(format!("logging.filter: {e}")))?;
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    let installed = match cfg.format {
        // Colours only on a terminal, so a log file gets no escape codes.
        LogFormat::Pretty => builder.with_ansi(std::io::stdout().is_terminal()).try_init(),
        LogFormat::Json => builder.json().with_current_span(true).with_span_list(false).try_init(),
    };
    installed.map_err(|e| AppError::Config(format!("logging: {e}")))
}
