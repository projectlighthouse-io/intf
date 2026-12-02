//! Typed config, loaded from `config/` by `configured`.
//!
//! `config/default.toml` always loads; `config/<APP_ENV>.toml` overrides it key by key.
//! Secrets are only read from env vars and never print (`config:show` redacts them).

use std::{net::SocketAddr, path::Path, time::Duration};

use configured::{ExposeSecret, Loaded, SecretString};
use serde::Deserialize;

use crate::{error::AppError, rate_limit::RateLimits};

/// Where the config files live, relative to the working directory.
pub const DIR: &str = "config";

/// The whole app config.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Name and public URL.
    pub app: AppConfig,
    /// HTTP listener.
    pub server: ServerConfig,
    /// SQLite database.
    pub database: DatabaseConfig,
    /// Log filter and format.
    pub logging: LoggingConfig,
    /// Who may create an account.
    #[serde(default)]
    pub accounts: AccountsConfig,
    /// Sign-in with GitHub or Google. A provider is on when its section is present.
    #[serde(default)]
    pub socialite: SocialConfig,
    /// Agent timing: when a machine counts as offline, how long a join waits for its handshake.
    #[serde(default)]
    pub agents: AgentsConfig,
    /// Alert channels.
    #[serde(default)]
    pub alerts: AlertsConfig,
    /// SQLite backups: where, how many, when, and an optional bucket.
    #[serde(default)]
    pub backup: crate::backup::BackupConfig,
    /// Browser sessions: cookie name, lifetime, SameSite. `secure` is ignored: it comes
    /// from `server.secure_cookies`.
    #[serde(default)]
    pub session: session::Config,
    /// Outgoing mail. Defaults to the `log` driver.
    #[serde(default)]
    pub mail: crate::mailer::MailConfig,
    /// Encryption keys for values at rest.
    pub crypt: CryptConfig,
    /// One limit per feature; every [`crate::rate_limit::Feature`] must be present.
    pub rate_limits: RateLimits,
}

/// `[app]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    /// Shown in mail and authenticator apps.
    pub name: String,
    /// Where people reach the panel, e.g. `https://panel.sam.dev`. Links in mail point
    /// here, and passkeys are bound to its host.
    pub url: String,
}

/// `[accounts]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountsConfig {
    /// Anyone who reaches the panel may sign up. Off: only the first account can be
    /// created that way (the owner); everyone else is added by them.
    #[serde(default)]
    pub registration_open: bool,
    /// Shortest password accepted. Long beats complex.
    #[serde(default = "default_min_password")]
    pub min_password_length: usize,
}

fn default_min_password() -> usize {
    12
}

impl Default for AccountsConfig {
    fn default() -> Self {
        Self { registration_open: false, min_password_length: default_min_password() }
    }
}

impl AccountsConfig {
    /// `Err` with the form message when `password` is shorter than allowed.
    pub fn check_password(&self, password: &str) -> Result<(), String> {
        if password.chars().count() < self.min_password_length {
            Err(format!("Use at least {} characters.", self.min_password_length))
        } else {
            Ok(())
        }
    }
}

/// `[socialite]`: one optional section per provider.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialConfig {
    /// `[socialite.github]`.
    pub github: Option<socialite::ProviderConfig>,
    /// `[socialite.google]`.
    pub google: Option<socialite::ProviderConfig>,
}

/// `[alerts]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AlertsConfig {
    /// Let channels post to loopback, private, link-local and mesh addresses. Off in
    /// production: a channel must not be a way into the panel's own network.
    pub allow_private_targets: bool,
}

/// `[agents]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AgentsConfig {
    /// No heartbeat for this long: offline. Agents beat every 15 seconds.
    #[serde(with = "configured::duration")]
    pub offline_after: Duration,
    /// A join that hasn't seen a handshake with the hub by then has failed.
    #[serde(with = "configured::duration")]
    pub handshake_timeout: Duration,
    /// How often the server checks for both.
    #[serde(with = "configured::duration")]
    pub check_every: Duration,
    /// Raw health samples older than this are deleted (rollups stay longer).
    #[serde(with = "configured::duration")]
    pub metrics_retention: Duration,
    /// A terminal nobody typed in for this long is closed.
    #[serde(with = "configured::duration")]
    pub terminal_idle: Duration,
    /// Log lines each machine may ship per minute; the rest is dropped and counted.
    pub log_lines_per_minute: u32,
}

impl Default for AgentsConfig {
    fn default() -> Self {
        Self {
            offline_after: Duration::from_secs(60),
            handshake_timeout: Duration::from_secs(25),
            check_every: Duration::from_secs(5),
            metrics_retention: Duration::from_secs(48 * 3600),
            terminal_idle: Duration::from_secs(15 * 60),
            log_lines_per_minute: 6000,
        }
    }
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
    /// Mark every cookie (session, CSRF, remember me, trusted browser) `Secure`, so
    /// browsers send it over HTTPS only. On by default; off only for local HTTP.
    #[serde(default = "yes")]
    pub secure_cookies: bool,
    /// The Vite dev server, e.g. `http://localhost:5173`, allowed by the CSP. Development
    /// only; unset in production.
    #[serde(default)]
    pub dev_origin: Option<String>,
    /// Where `resources/` and `public/` are. Default: the working directory.
    #[serde(default = "here")]
    pub root: std::path::PathBuf,
    /// On SIGTERM, how long open requests get to finish. Platforms wait about 30 s before
    /// killing the process.
    #[serde(default = "drain_grace", with = "configured::duration")]
    pub drain_grace: Duration,
}

/// Platforms (App Platform and the like) say where to listen with `PORT`: then listen on
/// every interface at that port. An explicit `INTF_ADDR` always wins.
fn listen_addr(configured: SocketAddr, port: Option<&str>, explicit: bool) -> Result<SocketAddr, AppError> {
    match port {
        Some(port) if !explicit => {
            let port: u16 = port.parse().map_err(|_| AppError::Config(format!("PORT: `{port}` isn't a port")))?;
            Ok(SocketAddr::from(([0, 0, 0, 0], port)))
        }
        _ => Ok(configured),
    }
}

fn drain_grace() -> Duration {
    Duration::from_secs(25)
}

fn here() -> std::path::PathBuf {
    std::path::PathBuf::from(".")
}

fn yes() -> bool {
    true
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
    /// The cookie signing/encryption codec, keyed from `APP_KEY`. The key was checked at load.
    pub fn cookie_codec(&self) -> Result<securecookie::Codec, AppError> {
        securecookie::Keys::parse(self.crypt.app_key.expose_secret())
            .map(securecookie::Codec::new)
            .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))
    }

    /// Load and check the config in `dir`, or the embedded copy when `dir` has none. Fails
    /// on missing env vars, unknown keys,
    /// malformed values or an unusable `APP_KEY`, so a bad deploy stops at startup.
    pub fn load(dir: impl AsRef<Path>) -> Result<Loaded<Self>, AppError> {
        // A checkout reads config/ from disk (edit and restart); a deployed binary carries
        // its own copy and needs nothing beside it. Env vars override either way.
        let dir = dir.as_ref();
        let mut loaded = if dir.join("default.toml").is_file() {
            configured::load::<Self>(dir)?
        } else {
            configured::load_str::<Self>(crate::embedded::CONFIG)?
        };
        let port = std::env::var("PORT").ok();
        let explicit = std::env::var_os("INTF_ADDR").is_some();
        loaded.value.server.addr = listen_addr(loaded.value.server.addr, port.as_deref(), explicit)?;
        loaded.value.check()?;
        Ok(loaded)
    }

    fn check(&self) -> Result<(), AppError> {
        // The error never includes the key itself.
        crypt::Keys::parse(self.crypt.app_key.expose_secret())
            .map_err(|e| AppError::Config(format!("crypt.app_key: {e}")))?;
        self.cookie_codec()?;
        if !(self.app.url.starts_with("https://") || self.app.url.starts_with("http://")) {
            return Err(AppError::Config("app.url: must start with https:// or http://".into()));
        }
        let floor = crate::requests::accounts::PASSWORD_FLOOR;
        if self.accounts.min_password_length < floor || self.accounts.min_password_length > 128 {
            return Err(AppError::Config(format!("accounts.min_password_length: between {floor} and 128")));
        }
        crate::mailer::from_env(&self.mail).map_err(|e| AppError::Config(format!("mail.from: {e}")))?;
        if self.mail.queue {
            return Err(AppError::Config("mail.queue: there is no queue worker yet; set it to false".into()));
        }
        self.backup.check()?;
        crate::rate_limit::check(&self.rate_limits).map_err(AppError::Config)
    }
}

/// Laravel's environment, built from our config: our names and values are the source of
/// truth, and Laravel never reads the process env or `.env` itself (several names mean other
/// things to it, such as `LOG_FORMAT=pretty`). The database goes over in code instead
/// (`database::laravel_connection`), so SQLite keeps its pragmas.
pub fn laravel_env(cfg: &Config) -> laravel::config::Env {
    use configured::ExposeSecret;
    // `APP_KEY` is ours, newest first; Laravel wants one key and the rest as previous keys,
    // each as `base64:…`.
    let mut keys = cfg
        .crypt
        .app_key
        .expose_secret()
        .split(',')
        .map(|k| format!("base64:{}", k.trim().trim_start_matches("base64:")));
    let key = keys.next().unwrap_or_default();
    let previous = keys.collect::<Vec<_>>().join(",");
    let format = match cfg.logging.format {
        LogFormat::Pretty => "text",
        LogFormat::Json => "json",
    };
    let mut env = vec![
        ("APP_NAME", cfg.app.name.clone()),
        ("APP_URL", cfg.app.url.clone()),
        ("APP_DEBUG", "false".to_owned()),
        ("APP_KEY", key),
        ("LOG_FORMAT", format.to_owned()),
        ("RUST_LOG", cfg.logging.filter.clone()),
    ];
    if !previous.is_empty() {
        env.push(("APP_PREVIOUS_KEYS", previous));
    }
    // A bad sender stops startup in `check`; here it only leaves Laravel's default.
    env.extend(crate::mailer::from_env(&cfg.mail).unwrap_or_default());
    if let Ok(app_env) = std::env::var("APP_ENV") {
        env.push(("APP_ENV", app_env));
    }
    laravel::config::Env::from_iter(env)
}

/// `config:show`: every key set in files or env vars. Secrets print as `<redacted>`.
pub fn show() -> Result<(), AppError> {
    println!("{}", Config::load(DIR)?.listing.show());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_from_the_platform() {
        let conf: SocketAddr = "127.0.0.1:3000".parse().expect("addr");
        assert_eq!(listen_addr(conf, None, false).expect("ok"), conf);
        assert_eq!(listen_addr(conf, Some("8080"), false).expect("ok").to_string(), "0.0.0.0:8080");
        assert_eq!(listen_addr(conf, Some("8080"), true).expect("ok"), conf, "INTF_ADDR wins");
        assert!(listen_addr(conf, Some("http"), false).is_err());
    }
}
