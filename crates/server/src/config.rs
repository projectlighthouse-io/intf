//! Typed config, loaded from `config/` by `configured`.
//!
//! `config/default.toml` always loads; `config/<APP_ENV>.toml` overrides it key by key.
//! Secrets are only read from env vars and never print (`config:show` redacts them).

use std::{net::SocketAddr, path::Path, time::Duration};

use configured::{ExposeSecret, Loaded, SecretString};
use serde::Deserialize;

use crate::{error::AppError, rate_limit::RateLimits, state::App};

/// Where the config files live, relative to the working directory.
pub const DIR: &str = "config";

/// The whole app config.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// HTTP listener.
    pub server: ServerConfig,
    /// SQLite database.
    pub database: DatabaseConfig,
    /// Log filter and format.
    pub logging: LoggingConfig,
    /// Outgoing mail. Defaults to the `log` driver.
    #[serde(default)]
    pub mail: mail::Config,
    /// Encryption keys for values at rest.
    pub crypt: CryptConfig,
    /// One limit per feature; every [`crate::rate_limit::Feature`] must be present.
    pub rate_limits: RateLimits,
}

/// `[server]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Address to listen on.
    pub addr: SocketAddr,
    /// Send `Strict-Transport-Security`. Only true when served over HTTPS, or browsers
    /// will refuse plain HTTP to this host for a year.
    #[serde(default)]
    pub hsts: bool,
    /// Reverse proxies (IPs or CIDRs) whose `X-Forwarded-For` is believed. Empty: the
    /// TCP peer is the client.
    #[serde(default)]
    pub trusted_proxies: Vec<ipnet::IpNet>,
}

/// `[database]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    /// `sqlite://path/to/file.db` or `sqlite::memory:`.
    pub url: String,
    /// How long a connection waits on the write lock before `SQLITE_BUSY`.
    #[serde(with = "configured::duration")]
    pub busy_timeout: Duration,
    /// Pool size and timeouts.
    #[serde(default)]
    pub pool: db::PoolConfig,
}

/// `[logging]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggingConfig {
    /// `tracing` env-filter directives, e.g. `info,server=debug`.
    pub filter: String,
    /// Output format.
    pub format: LogFormat,
}

/// How log lines are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Human-readable, for a terminal.
    Pretty,
    /// One JSON object per line, for log shippers.
    Json,
}

/// `[crypt]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CryptConfig {
    /// Comma-separated base64 keys, newest first.
    pub app_key: SecretString,
}

impl Config {
    /// Load and check the config in `dir`. Fails on missing env vars, unknown keys,
    /// malformed values or an unusable `APP_KEY`, so a bad deploy stops at startup.
    pub fn load(dir: impl AsRef<Path>) -> Result<Loaded<Self>, AppError> {
        let loaded = configured::load::<Self>(dir)?;
        loaded.value.check()?;
        Ok(loaded)
    }

    fn check(&self) -> Result<(), AppError> {
        // The error never includes the key itself.
        crypt::Keys::parse(self.crypt.app_key.expose_secret())
            .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
        crate::rate_limit::check(&self.rate_limits).map_err(AppError::Config)
    }
}

/// Arguments for `config:show`.
#[derive(clap::Args)]
pub struct ShowArgs {}

/// `config:show`: every key set in files or env vars. Secrets print as `<redacted>`.
pub async fn show(_: &App, _: ShowArgs) -> Result<(), AppError> {
    println!("{}", Config::load(DIR)?.listing.show());
    Ok(())
}
