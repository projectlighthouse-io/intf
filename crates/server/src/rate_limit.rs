//! Rate limits per feature (login, join, ping, ...), not per route: one feature can be
//! reached from several routes and must share one budget. Counting is Laravel's
//! (`laravel::rate_limit`, over the default cache store); this module maps `[rate_limits]`
//! onto it and builds the keys.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    fmt::Write as _,
    net::IpAddr,
    sync::Arc,
    time::Duration,
};

use laravel::rate_limit::{self as laravel_limit, Limit, TooManyAttempts};
use serde::Deserialize;

use crate::error::AppError;

/// A rate-limited feature. The config key is the snake_case name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// Password sign-in attempts.
    Login,
    /// Two-factor code attempts.
    TwoFactor,
    /// New account sign-ups.
    Register,
    /// Password reset emails.
    PasswordReset,
    /// Agent join requests (token exchange).
    Join,
    /// Agent long-lived connection attempts.
    AgentConnect,
    /// Ping runs started from the UI.
    Ping,
    /// Terminal sessions opened.
    TerminalOpen,
    /// API calls with a token.
    Api,
    /// "Send test" on an alert channel.
    AlertTest,
}

impl Feature {
    /// Every feature. Config must set a limit for each.
    pub const ALL: [Self; 10] = [
        Self::Login,
        Self::TwoFactor,
        Self::Register,
        Self::PasswordReset,
        Self::Join,
        Self::AgentConnect,
        Self::Ping,
        Self::TerminalOpen,
        Self::Api,
        Self::AlertTest,
    ];

    /// The config key, e.g. `two_factor`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::TwoFactor => "two_factor",
            Self::Register => "register",
            Self::PasswordReset => "password_reset",
            Self::Join => "join",
            Self::AgentConnect => "agent_connect",
            Self::Ping => "ping",
            Self::TerminalOpen => "terminal_open",
            Self::Api => "api",
            Self::AlertTest => "alert_test",
        }
    }

    /// Whether this limit is what stands between a guesser and a secret a person can remember
    /// or read off a phone (a password, a six-digit code). These get [`RateLimit::limit`]'s
    /// strict form. Join tokens are 256 random bits, so `join` isn't one.
    pub fn guards_a_guessable_secret(self) -> bool {
        matches!(self, Self::Login | Self::TwoFactor)
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `[rate_limits]`: a limit for each feature.
pub type RateLimits = BTreeMap<Feature, RateLimit>;

/// One feature's limit: at most `max` hits per `per`, counted separately for each `by`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimit {
    /// The window length.
    pub per: Per,
    /// Hits allowed in one window. Must be at least 1.
    pub max: u64,
    /// What is counted separately, e.g. `ip+email`. Not called `key`: the config loader
    /// redacts fields named like secrets.
    pub by: KeySpec,
}

impl RateLimit {
    /// As a Laravel limit. Laravel's limiter is a token bucket (GCRA), not a window: a key
    /// starts with `max` attempts and gets one back every `span / max`.
    ///
    /// - Most features: `max` per `per`, as configured. The old sliding window's steady rate
    ///   (`max` per `per`); at most `2 * max - 1` within any one `per`, which the old window's
    ///   estimate also let through across a boundary.
    /// - Features that [guard a guessable secret](Feature::guards_a_guessable_secret): `max`
    ///   per `max * per`. The same first burst of `max`, then one attempt back each `per`. Never
    ///   more than `max` within any `per` (the old window allowed `2 * max - 1`), and a steady
    ///   rate of one per `per` (the old window's was close to `max` per `per`).
    ///
    /// # Panics
    /// When `max` is 0 or past `u32::MAX`; [`check`] refuses such a config at startup.
    pub fn limit(&self, feature: Feature) -> Limit {
        let max = u32::try_from(self.max).expect("rate_limits: checked at startup");
        let span = if feature.guards_a_guessable_secret() { self.per.duration() * max } else { self.per.duration() };
        Limit::per(max, span)
    }
}

/// A rate-limit window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Per {
    /// One second.
    Second,
    /// One minute.
    Minute,
    /// One hour.
    Hour,
    /// One day.
    Day,
}

impl Per {
    /// The window as a duration.
    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Second => 1,
            Self::Minute => 60,
            Self::Hour => 60 * 60,
            Self::Day => 24 * 60 * 60,
        })
    }
}

/// One part of a rate-limit key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPart {
    /// Client IP address.
    Ip,
    /// Email address from the request, case-folded.
    Email,
    /// Signed-in user.
    User,
    /// Agent machine.
    Machine,
    /// API token.
    Token,
}

/// What a limit counts by: one or more distinct [`KeyPart`]s, written `ip+email` in config.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct KeySpec(Vec<KeyPart>);

impl KeySpec {
    /// The parts, in config order.
    pub fn parts(&self) -> &[KeyPart] {
        &self.0
    }
}

impl TryFrom<String> for KeySpec {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        let mut parts = Vec::new();
        for name in s.split('+').map(str::trim) {
            let part = match name {
                "ip" => KeyPart::Ip,
                "email" => KeyPart::Email,
                "user" => KeyPart::User,
                "machine" => KeyPart::Machine,
                "token" => KeyPart::Token,
                other => {
                    return Err(format!("unknown rate limit key `{other}`: use ip, email, user, machine, token"));
                }
            };
            if parts.contains(&part) {
                return Err(format!("rate limit key `{name}` is repeated"));
            }
            parts.push(part);
        }
        Ok(Self(parts))
    }
}

/// Every feature has a limit, and no `max` is zero or past what Laravel counts (`u32::MAX`). A
/// missing limit would silently leave a feature unprotected, so this is a startup error.
pub fn check(limits: &RateLimits) -> Result<(), String> {
    let missing: Vec<&str> = Feature::ALL.iter().filter(|f| !limits.contains_key(f)).map(|f| f.as_str()).collect();
    if !missing.is_empty() {
        return Err(format!("rate_limits: no limit for {}", missing.join(", ")));
    }
    if let Some((f, _)) = limits.iter().find(|(_, l)| l.max == 0) {
        return Err(format!("rate_limits.{f}: max must be at least 1"));
    }
    match limits.iter().find(|(_, l)| u32::try_from(l.max).is_err()) {
        Some((f, _)) => Err(format!("rate_limits.{f}: max must be at most {}", u32::MAX)),
        None => Ok(()),
    }
}

/// Who a hit counts against. Fill in what the request has; a limit whose `by` needs a
/// part that is missing fails loudly rather than skipping the limit.
#[derive(Debug, Default, Clone, Copy)]
pub struct Subject<'a> {
    /// Client IP.
    pub ip: Option<IpAddr>,
    /// Email from the form, as typed. Case-folded before counting.
    pub email: Option<&'a str>,
    /// Signed-in user id.
    pub user: Option<i64>,
    /// Agent machine id.
    pub machine: Option<i64>,
    /// API token id.
    pub token: Option<i64>,
}

/// Every feature's limit and what it counts by, built from `[rate_limits]`. Cheap to clone.
///
/// Counts live in Laravel's default cache store (`laravel::rate_limit`), which is the
/// `memory` store: our Laravel env never sets `CACHE_STORE`. So, as before, one instance's
/// counts, reset on restart, and each application (each test) has its own. Several instances
/// would point the default store at the database or Redis; nothing here or in callers changes.
#[derive(Clone)]
pub struct RateLimiter {
    limits: Arc<HashMap<Feature, (KeySpec, Limit)>>,
}

impl RateLimiter {
    /// Every feature's limit. Fails like [`check`] on missing, zero or oversized limits.
    pub fn new(cfg: &RateLimits) -> Result<Self, AppError> {
        check(cfg).map_err(AppError::Config)?;
        let limits = cfg.iter().map(|(&f, l)| (f, (l.by.clone(), l.limit(f)))).collect();
        Ok(Self { limits: Arc::new(limits) })
    }

    /// `feature`'s limit for a flow that keys hits itself and counts only failures (login:
    /// email and IP; two-factor: user and IP). Its `by` is not used.
    pub fn failures(&self, feature: Feature) -> Option<Failures> {
        self.limits.get(&feature).map(|&(_, limit)| Failures(limit))
    }

    /// Count one hit of `feature` for `who`. Over the limit (and then not counted):
    /// [`AppError::TooManyRequests`], which answers `429` with `Retry-After`.
    pub async fn hit(&self, feature: Feature, who: &Subject<'_>) -> Result<(), AppError> {
        let (by, limit) =
            self.limits.get(&feature).ok_or_else(|| AppError::RateLimit(format!("no limiter for {feature}")))?;
        let key = key(feature, by, who)?;
        let attempt =
            laravel_limit::attempt(&key, *limit).await.map_err(|e| AppError::RateLimit(format!("{feature}: {e}")))?;
        attempt.map(drop).map_err(|over| {
            tracing::warn!(%feature, "rate limited");
            too_many(&over)
        })
    }
}

/// One feature's limit over keys a flow makes itself, counting only failures:
/// [`check`](Self::check) before the work, [`hit`](Self::hit) when it fails,
/// [`clear`](Self::clear) when it succeeds.
#[derive(Debug, Clone, Copy)]
pub struct Failures(Limit);

impl Failures {
    /// Refuse while `key` is over the limit: [`AppError::TooManyRequests`]. Counts nothing.
    pub async fn check(&self, key: &str) -> Result<(), AppError> {
        let quota = laravel_limit::check(key, self.0).await.map_err(store_error)?;
        quota.map(drop).map_err(|over| too_many(&over))
    }

    /// Count a failure.
    pub async fn hit(&self, key: &str) -> Result<(), AppError> {
        laravel_limit::hit(key, self.0).await.map_err(store_error)
    }

    /// Forget `key`'s failures, after a success.
    pub async fn clear(&self, key: &str) -> Result<(), AppError> {
        laravel_limit::clear(key).await.map_err(store_error)
    }
}

fn too_many(over: &TooManyAttempts) -> AppError {
    AppError::TooManyRequests { retry_after: over.retry_after().into() }
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store_error)`
fn store_error(e: laravel::Error) -> AppError {
    AppError::RateLimit(e.to_string())
}

/// `login:ip=10.0.0.1|email=ada@example.com`. Parts in config order.
fn key(feature: Feature, by: &KeySpec, who: &Subject<'_>) -> Result<String, AppError> {
    let missing = |part: &str| AppError::RateLimit(format!("{feature} is limited by {part}, but the request has none"));
    let mut key = feature.as_str().to_owned();
    for (i, part) in by.parts().iter().enumerate() {
        let sep = if i == 0 { ':' } else { '|' };
        // Writing to a String cannot fail.
        let _ = match part {
            KeyPart::Ip => write!(key, "{sep}ip={}", who.ip.ok_or_else(|| missing("ip"))?),
            KeyPart::Email => {
                write!(key, "{sep}email={}", who.email.ok_or_else(|| missing("email"))?.trim().to_lowercase())
            }
            KeyPart::User => write!(key, "{sep}user={}", who.user.ok_or_else(|| missing("user"))?),
            KeyPart::Machine => write!(key, "{sep}machine={}", who.machine.ok_or_else(|| missing("machine"))?),
            KeyPart::Token => write!(key, "{sep}token={}", who.token.ok_or_else(|| missing("token"))?),
        };
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use serde::de::IntoDeserializer;

    use super::*;

    fn limit(max: u64) -> RateLimit {
        RateLimit { per: Per::Minute, max, by: KeySpec(vec![KeyPart::Ip]) }
    }

    #[test]
    fn check_needs_every_feature_with_a_nonzero_max() {
        let mut limits: RateLimits = Feature::ALL.iter().map(|&f| (f, limit(1))).collect();
        assert!(check(&limits).is_ok());

        limits.insert(Feature::Ping, limit(0));
        assert!(check(&limits).expect_err("max 0").contains("ping"));

        limits.remove(&Feature::Api);
        assert!(check(&limits).expect_err("missing api").contains("api"));
    }

    #[test]
    fn check_refuses_a_max_laravel_cant_count() {
        let mut limits: RateLimits = Feature::ALL.iter().map(|&f| (f, limit(1))).collect();
        limits.insert(Feature::Api, limit(u64::from(u32::MAX) + 1));
        assert!(check(&limits).expect_err("too big").contains("api"));
    }

    #[test]
    fn secret_guarding_limits_never_pass_max_in_one_window() {
        let five = limit(5);
        assert_eq!(five.limit(Feature::Login), Limit::per(5, Duration::from_secs(5 * 60)), "5, then one a minute");
        assert_eq!(five.limit(Feature::TwoFactor), Limit::per(5, Duration::from_secs(5 * 60)));
        assert_eq!(five.limit(Feature::Ping), Limit::per_minute(5), "5 a minute");
    }

    fn ip(last: u8) -> Option<IpAddr> {
        Some(IpAddr::from([10, 0, 0, last]))
    }

    fn limiter(max: u64, by: &str) -> RateLimiter {
        let spec = KeySpec::try_from(by.to_owned()).expect("spec");
        let cfg: RateLimits =
            Feature::ALL.iter().map(|&f| (f, RateLimit { per: Per::Minute, max, by: spec.clone() })).collect();
        RateLimiter::new(&cfg).expect("limiter")
    }

    /// A bare application: counts go to its own memory cache store.
    fn app() -> laravel::Application {
        laravel::Application::configure().replace_env(laravel::config::Env::default()).create()
    }

    /// What the old store contract checked, now on Laravel's cache: denies past `max` with a
    /// `Retry-After`, counts keys and features apart, folds email case, never passes a hit
    /// missing a key part; failures are refused once over and forgotten on clear.
    #[laravel::test(app = app)]
    async fn counts_on_laravels_cache() {
        let l = limiter(2, "ip");
        let who = Subject { ip: ip(1), ..Subject::default() };
        l.hit(Feature::Join, &who).await.expect("1st");
        l.hit(Feature::Join, &who).await.expect("2nd");
        match l.hit(Feature::Join, &who).await {
            Err(AppError::TooManyRequests { retry_after }) => assert!(retry_after > Duration::ZERO),
            other => panic!("expected 429, got {other:?}"),
        }

        let l = limiter(1, "ip");
        let a = Subject { ip: ip(2), ..Subject::default() };
        let b = Subject { ip: ip(3), ..Subject::default() };
        l.hit(Feature::Ping, &a).await.expect("a");
        l.hit(Feature::Ping, &b).await.expect("other ip");
        l.hit(Feature::TerminalOpen, &a).await.expect("other feature");
        assert!(l.hit(Feature::Ping, &a).await.is_err(), "keys and features are counted apart");

        let l = limiter(1, "ip+email");
        let who = |email| Subject { ip: ip(4), email: Some(email), ..Subject::default() };
        l.hit(Feature::Register, &who("Ada@Example.com")).await.expect("first");
        assert!(l.hit(Feature::Register, &who(" ada@example.com")).await.is_err(), "email is case-folded");

        let l = limiter(5, "ip+email");
        let err = l.hit(Feature::Register, &Subject { ip: ip(5), ..Subject::default() }).await;
        assert!(matches!(err, Err(AppError::RateLimit(m)) if m.contains("email")), "a missing part is an error");

        let failures = limiter(2, "ip").failures(Feature::Login).expect("login");
        failures.check("login:x").await.expect("nothing counted yet");
        failures.hit("login:x").await.expect("1st failure");
        failures.hit("login:x").await.expect("2nd failure");
        assert!(matches!(failures.check("login:x").await, Err(AppError::TooManyRequests { .. })));
        failures.clear("login:x").await.expect("clear");
        failures.check("login:x").await.expect("cleared");
    }

    #[test]
    fn key_spec_parses_parts_in_order() {
        let k = KeySpec::try_from("ip+email".to_owned()).expect("valid spec");
        assert_eq!(k.parts(), [KeyPart::Ip, KeyPart::Email]);
    }

    #[test]
    fn key_spec_rejects_unknown_and_repeated_parts() {
        assert!(KeySpec::try_from("ip+cookie".to_owned()).is_err());
        assert!(KeySpec::try_from("ip+ip".to_owned()).is_err());
        assert!(KeySpec::try_from(String::new()).is_err());
    }

    #[test]
    fn feature_names_match_serde() {
        for f in Feature::ALL {
            let de = IntoDeserializer::<serde::de::value::Error>::into_deserializer(f.as_str());
            assert_eq!(Feature::deserialize(de).expect("known feature"), f);
        }
    }
}
