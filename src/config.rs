//! Typed config, loaded from `config/` ([`files`]) with env vars read through Laravel's
//! [`Env`](laravel::config::Env).
//!
//! `config/default.toml` always loads; `config/<APP_ENV>.toml` overrides it key by key.
//! Secrets are only read from env vars and never print (`config:show` redacts them).

mod files;

use std::{net::SocketAddr, path::Path, time::Duration};

pub use files::{Listing, LoadError, Loaded};
/// Secrets in the config (`APP_KEY`, OAuth client secrets, the mail URL, bucket keys):
/// `Debug` prints `[REDACTED]`, and the value is only reachable through [`ExposeSecret`].
pub use secrecy::{ExposeSecret, SecretString};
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
    pub session: SessionConfig,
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
    /// `Err` with the form message when a new `password` is shorter than allowed, or longer
    /// than bcrypt reads ([`laravel::hash::MAX_PASSWORD_BYTES`], 72 bytes of UTF-8).
    pub fn check_password(&self, password: &str) -> Result<(), String> {
        if password.chars().count() < self.min_password_length {
            Err(format!("Use at least {} characters.", self.min_password_length))
        } else if password.len() > laravel::hash::MAX_PASSWORD_BYTES {
            Err(format!("Must be at most {} bytes.", laravel::hash::MAX_PASSWORD_BYTES))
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
    pub github: Option<crate::social::ProviderConfig>,
    /// `[socialite.google]`.
    pub google: Option<crate::social::ProviderConfig>,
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
    #[serde(with = "duration")]
    pub offline_after: Duration,
    /// A join that hasn't seen a handshake with the hub by then has failed.
    #[serde(with = "duration")]
    pub handshake_timeout: Duration,
    /// How often the server checks for both.
    #[serde(with = "duration")]
    pub check_every: Duration,
    /// Raw health samples older than this are deleted (rollups stay longer).
    #[serde(with = "duration")]
    pub metrics_retention: Duration,
    /// A terminal nobody typed in for this long is closed.
    #[serde(with = "duration")]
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

/// `[session]`: the browser session's cookie. The keys the toolkit's session crate read, so
/// existing config files keep loading.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SessionConfig {
    /// The session cookie's name.
    pub cookie_name: String,
    /// How long an idle session lasts.
    #[serde(with = "duration")]
    pub lifetime: Duration,
    /// The cookie's `SameSite`.
    pub same_site: SameSite,
    /// Ignored: `server.secure_cookies` decides. Still accepted, as the toolkit's config had it.
    pub secure: bool,
}

/// Cookie `session`, 14 days, `SameSite=Lax`: the toolkit's defaults.
impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            cookie_name: "session".into(),
            lifetime: Duration::from_secs(14 * 86_400),
            same_site: SameSite::Lax,
            secure: true,
        }
    }
}

impl SessionConfig {
    /// A cookie name, lifetime and SameSite a browser keeps.
    fn check(&self, secure_cookies: bool) -> Result<(), AppError> {
        let token = |c: u8| c.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&c);
        if self.cookie_name.is_empty() || !self.cookie_name.bytes().all(token) {
            return Err(AppError::Config(format!("session.cookie_name: `{}` isn't a cookie name", self.cookie_name)));
        }
        if self.lifetime.as_secs() == 0 {
            return Err(AppError::Config("session.lifetime: at least one second".into()));
        }
        if self.same_site == SameSite::None && !secure_cookies {
            return Err(AppError::Config("session.same_site: `none` needs server.secure_cookies".into()));
        }
        Ok(())
    }
}

/// A cookie's `SameSite`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SameSite {
    /// Sent with same-site requests only.
    Strict,
    /// Also sent with top-level navigations from other sites.
    Lax,
    /// Sent everywhere; needs `Secure`.
    None,
}

impl From<SameSite> for laravel::cookie::SameSite {
    fn from(s: SameSite) -> Self {
        match s {
            SameSite::Strict => Self::Strict,
            SameSite::Lax => Self::Lax,
            SameSite::None => Self::None,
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
    #[serde(default = "drain_grace", with = "duration")]
    pub drain_grace: Duration,
}

/// `SERVER_HOST` and `SERVER_PORT` (Laravel's names) replace the host and the port of the
/// configured address (`INTF_ADDR`, or the default).
fn server_addr(configured: SocketAddr, host: Option<&str>, port: Option<&str>) -> Result<SocketAddr, AppError> {
    let ip = match host {
        Some("localhost") => std::net::IpAddr::from([127, 0, 0, 1]),
        Some(h) => h
            .trim_matches(['[', ']'])
            .parse()
            .map_err(|_| AppError::Config(format!("SERVER_HOST: `{h}` isn't an IP address")))?,
        None => configured.ip(),
    };
    let port = match port {
        Some(p) => p.parse().map_err(|_| AppError::Config(format!("SERVER_PORT: `{p}` isn't a port")))?,
        None => configured.port(),
    };
    Ok(SocketAddr::new(ip, port))
}

/// The sender from `MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME` (Laravel's names), each replacing
/// its half of `configured` (`MAIL_FROM`). A new address without a name is sent as `app_name`,
/// as Laravel does.
fn mail_from(configured: &str, address: Option<&str>, name: Option<&str>, app_name: &str) -> Result<String, AppError> {
    use lettre::message::Mailbox;
    let old: Option<Mailbox> = configured.trim().parse().ok();
    let email = match address {
        Some(a) => a
            .trim()
            .parse()
            .map_err(|_| AppError::Config(format!("MAIL_FROM_ADDRESS: `{a}` isn't an email address")))?,
        None => old
            .as_ref()
            .map(|m| m.email.clone())
            .ok_or_else(|| AppError::Config(format!("mail.from: `{configured}` isn't an email address")))?,
    };
    let name = match (name, address) {
        (Some(n), _) => Some(n.to_owned()),
        (None, Some(_)) => Some(app_name.to_owned()),
        (None, None) => old.and_then(|m| m.name),
    };
    Ok(Mailbox::new(name, email).to_string())
}

/// Platforms (App Platform and the like) say where to listen with `PORT`: then listen on
/// every interface at that port. An explicit `SERVER_HOST`, `SERVER_PORT` or `INTF_ADDR`
/// always wins.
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
    #[serde(with = "duration")]
    pub busy_timeout: Duration,
    /// Pool size and timeouts.
    #[serde(default)]
    pub pool: PoolConfig,
}

/// `[database.pool]`: the settings of the pool Laravel opens (its
/// [`ConnectionConfig`](laravel::config::database::ConnectionConfig) isn't read from files).
/// The keys and defaults the toolkit's `db::PoolConfig` had, so existing config files load.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PoolConfig {
    /// The most connections open at once.
    pub max_connections: u32,
    /// Ignored: Laravel's pool has no minimum and opens connections as they're needed.
    /// Still accepted, as the toolkit's config had it.
    pub min_connections: u32,
    /// How long waiting for a free connection may take before failing.
    #[serde(with = "duration")]
    pub acquire_timeout: Duration,
    /// Close connections idle this long. `"never"`: never.
    #[serde(with = "duration_or_never")]
    pub idle_timeout: Option<Duration>,
    /// Close connections this old. `"never"`: never.
    #[serde(with = "duration_or_never")]
    pub max_lifetime: Option<Duration>,
}

/// 10 connections, 30 s to acquire one, closed after 10 idle minutes or 30 minutes of use.
impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Some(Duration::from_secs(10 * 60)),
            max_lifetime: Some(Duration::from_secs(30 * 60)),
        }
    }
}

impl PoolConfig {
    /// Settings a pool can use.
    pub fn check(&self) -> Result<(), AppError> {
        let err = |m: &str| Err(AppError::Config(format!("database.pool: {m}")));
        if self.max_connections == 0 {
            return err("max_connections must be at least 1");
        }
        if self.min_connections > self.max_connections {
            return err("min_connections must not exceed max_connections");
        }
        if self.acquire_timeout.is_zero() {
            return err("acquire_timeout must be above zero");
        }
        if self.idle_timeout.is_some_and(|d| d.is_zero()) || self.max_lifetime.is_some_and(|d| d.is_zero()) {
            return err("idle_timeout and max_lifetime must be above zero; use \"never\" for never");
        }
        Ok(())
    }
}

/// A duration in config: `"90s"`, `"15m"`, `"2h"`, `"14d"`, `"1h 30m"`, `"250ms"`. Parsed by
/// Laravel's time library (jiff's friendly format, or ISO 8601 such as `"PT90S"`), with a day
/// as 24 hours and a week as 7 days. Months and years are refused: they have no fixed length.
/// `#[serde(with = "duration")]`.
pub mod duration {
    use std::time::Duration;

    use laravel::time::{Span, SpanRelativeTo};
    use serde::{Deserialize, Deserializer, de::Error};

    /// `s` as a duration, or why not.
    pub fn parse(s: &str) -> Result<Duration, String> {
        let bad = |why: &dyn std::fmt::Display| {
            format!("`{s}` isn't a duration such as \"90s\", \"15m\", \"2h\" or \"14d\": {why}")
        };
        let span: Span = s.trim().parse().map_err(|e| bad(&e))?;
        let exact = span.to_duration(SpanRelativeTo::days_are_24_hours()).map_err(|e| bad(&e))?;
        Duration::try_from(exact).map_err(|_| bad(&"it's negative"))
    }

    /// For `#[serde(with)]`.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        parse(&String::deserialize(d)?).map_err(D::Error::custom)
    }
}

/// [`duration`], or `"never"` for `None`: `#[serde(with = "duration_or_never")]`.
pub mod duration_or_never {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, de::Error};

    /// For `#[serde(with)]`.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
        match String::deserialize(d)?.as_str() {
            "never" => Ok(None),
            s => super::duration::parse(s).map(Some).map_err(D::Error::custom),
        }
    }
}

/// `[logging]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggingConfig {
    /// `tracing` env-filter directives, e.g. `info,intf=debug`.
    pub filter: String,
    /// Output format.
    pub format: LogFormat,
}

/// How log lines are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Human-readable, for a terminal. `text` is Laravel's name for it.
    #[serde(alias = "text")]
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
    /// Load and check the config in `dir`, or the embedded copy when `dir` has none. Fails
    /// on missing env vars, unknown keys,
    /// malformed values or an unusable `APP_KEY`, so a bad deploy stops at startup.
    pub fn load(dir: impl AsRef<Path>) -> Result<Loaded<Self>, AppError> {
        // A checkout reads config/ from disk (edit and restart); a deployed binary carries
        // its own copy and needs nothing beside it. Env vars (and `.env`) override either way.
        let env = laravel::config::Env::from_process();
        let mut loaded = files::load::<Self>(dir.as_ref(), crate::embedded::CONFIG, &env)?;
        let cfg = &mut loaded.value;
        let before = (cfg.server.addr, cfg.mail.from.clone(), cfg.logging.filter.clone(), cfg.session.lifetime);
        cfg.apply_laravel_env(&|var| env.get::<String>(var))?;
        let after = (cfg.server.addr, cfg.mail.from.clone(), cfg.logging.filter.clone(), cfg.session.lifetime);
        if before.0 != after.0 {
            loaded.listing.set("server.addr", after.0.to_string());
        }
        if before.1 != after.1 {
            loaded.listing.set("mail.from", after.1);
        }
        if before.2 != after.2 {
            loaded.listing.set("logging.filter", after.2);
        }
        if before.3 != after.3 {
            loaded.listing.set("session.lifetime", format!("{}m", after.3.as_secs() / 60));
        }
        loaded.value.check()?;
        Ok(loaded)
    }

    /// Laravel's names for settings intf first read under its own: each one, when set, wins
    /// over intf's older name, which keeps working for existing installs.
    ///
    /// - `SERVER_HOST`, `SERVER_PORT` over `INTF_ADDR` (each replaces its half of the address);
    ///   with none of the three, a platform's `PORT` listens on every interface.
    /// - `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` over `MAIL_FROM` (the name defaults to `APP_NAME`).
    /// - `APP_PREVIOUS_KEYS` (comma-separated) after `APP_KEY`; a comma list in `APP_KEY` still
    ///   works.
    /// - `LOG_LEVEL` when `RUST_LOG` is unset, as Laravel reads them.
    /// - `SESSION_LIFETIME`, in minutes as Laravel reads it, over `[session] lifetime`.
    fn apply_laravel_env(&mut self, env: &dyn Fn(&str) -> Option<String>) -> Result<(), AppError> {
        let (host, port) = (env("SERVER_HOST"), env("SERVER_PORT"));
        let explicit = host.is_some() || port.is_some() || env("INTF_ADDR").is_some();
        self.server.addr = server_addr(self.server.addr, host.as_deref(), port.as_deref())?;
        self.server.addr = listen_addr(self.server.addr, env("PORT").as_deref(), explicit)?;

        let (address, name) = (env("MAIL_FROM_ADDRESS"), env("MAIL_FROM_NAME"));
        if address.is_some() || name.is_some() {
            self.mail.from = mail_from(&self.mail.from, address.as_deref(), name.as_deref(), &self.app.name)?;
        }

        if let Some(previous) = env("APP_PREVIOUS_KEYS").filter(|p| !p.trim().is_empty()) {
            let keys = format!("{},{}", self.crypt.app_key.expose_secret(), previous.trim().trim_matches(','));
            self.crypt.app_key = keys.into();
        }

        if env("RUST_LOG").is_none()
            && let Some(level) = env("LOG_LEVEL")
        {
            self.logging.filter = level;
        }

        if let Some(minutes) = env("SESSION_LIFETIME") {
            let minutes: u64 = minutes
                .trim()
                .parse()
                .map_err(|_| AppError::Config(format!("SESSION_LIFETIME: `{minutes}` isn't a number of minutes")))?;
            self.session.lifetime = Duration::from_secs(minutes.saturating_mul(60));
        }
        Ok(())
    }

    fn check(&self) -> Result<(), AppError> {
        // The error never includes the key itself.
        identity::legacy::Keys::parse(self.crypt.app_key.expose_secret())
            .ok_or_else(|| AppError::Config("crypt.app_key: not a list of base64 32-byte keys".into()))?;
        if let Some(github) = &self.socialite.github {
            github.check().map_err(|e| AppError::Config(format!("socialite.github: {e}")))?;
        }
        if let Some(google) = &self.socialite.google {
            google.check().map_err(|e| AppError::Config(format!("socialite.google: {e}")))?;
        }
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
        self.session.check(self.server.secure_cookies)?;
        crate::rate_limit::check(&self.rate_limits).map_err(AppError::Config)
    }
}

/// Laravel's environment, built from our config: our names and values are the source of
/// truth, and Laravel never reads the process env or `.env` itself (several names mean other
/// things to it, such as `LOG_FORMAT=pretty`). The database goes over in code instead
/// (`database::laravel_connection`), so SQLite keeps its pragmas.
pub fn laravel_env(cfg: &Config) -> laravel::config::Env {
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
    // `.env` may set it too, and it isn't loaded into the process.
    if let Some(app_env) = laravel::config::Env::from_process().get::<String>("APP_ENV") {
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
    fn session_keys_load_as_the_toolkit_read_them() {
        let s: SessionConfig = serde_json::from_value(
            serde_json::json!({ "cookie_name": "intf_session", "lifetime": "14d", "same_site": "lax" }),
        )
        .expect("loads");
        assert_eq!(s.cookie_name, "intf_session");
        assert_eq!(s.lifetime, Duration::from_secs(14 * 86_400));
        assert_eq!(s.same_site, SameSite::Lax);
        let with_secure: Result<SessionConfig, _> = serde_json::from_value(serde_json::json!({ "secure": false }));
        assert!(with_secure.is_ok(), "`secure` is still accepted");
        let unknown: Result<SessionConfig, _> = serde_json::from_value(serde_json::json!({ "domain": "x" }));
        assert!(unknown.is_err(), "unknown keys are an error");
        assert!(s.check(true).is_ok());
        let none = SessionConfig { same_site: SameSite::None, ..SessionConfig::default() };
        assert!(none.check(false).is_err(), "SameSite=None needs Secure");
        assert!(SessionConfig { cookie_name: "a b".into(), ..SessionConfig::default() }.check(true).is_err());
    }

    #[test]
    fn port_from_the_platform() {
        let conf: SocketAddr = "127.0.0.1:3000".parse().expect("addr");
        assert_eq!(listen_addr(conf, None, false).expect("ok"), conf);
        assert_eq!(listen_addr(conf, Some("8080"), false).expect("ok").to_string(), "0.0.0.0:8080");
        assert_eq!(listen_addr(conf, Some("8080"), true).expect("ok"), conf, "INTF_ADDR wins");
        assert!(listen_addr(conf, Some("http"), false).is_err());
    }

    #[test]
    fn laravels_server_host_and_port_replace_each_half() {
        let conf: SocketAddr = "127.0.0.1:3000".parse().expect("addr");
        assert_eq!(server_addr(conf, None, None).expect("ok"), conf);
        assert_eq!(server_addr(conf, Some("0.0.0.0"), None).expect("ok").to_string(), "0.0.0.0:3000");
        assert_eq!(server_addr(conf, None, Some("8000")).expect("ok").to_string(), "127.0.0.1:8000");
        assert_eq!(server_addr(conf, Some("::"), Some("80")).expect("ok").to_string(), "[::]:80");
        assert!(server_addr(conf, Some("example.com"), None).is_err());
    }

    #[test]
    fn laravels_mail_from_replaces_each_half() {
        let conf = "intf <noreply@intf.localhost>";
        assert_eq!(mail_from(conf, None, Some("Ops"), "intf").expect("ok"), "Ops <noreply@intf.localhost>");
        assert_eq!(mail_from(conf, Some("a@b.test"), None, "Panel").expect("ok"), "Panel <a@b.test>");
        assert_eq!(mail_from(conf, Some("a@b.test"), Some("Ops"), "x").expect("ok"), "Ops <a@b.test>");
        assert!(mail_from(conf, Some("nope"), None, "x").is_err());
    }
}
