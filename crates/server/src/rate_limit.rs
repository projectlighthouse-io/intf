//! Rate limits per feature (login, join, ping, ...), not per route: one feature can be
//! reached from several routes and must share one budget.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    fmt::Write as _,
    net::IpAddr,
    sync::Arc,
    time::Duration,
};

use serde::Deserialize;
use throttle::{Limiter, MemoryStore, SlidingWindow, Store};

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
    /// What is counted separately, e.g. `ip+email`. Not called `key`: `configured`
    /// redacts fields named like secrets.
    pub by: KeySpec,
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

/// Every feature has a limit and no limit is zero. A missing limit would silently leave
/// a feature unprotected, so this is a startup error.
pub fn check(limits: &RateLimits) -> Result<(), String> {
    let missing: Vec<&str> = Feature::ALL.iter().filter(|f| !limits.contains_key(f)).map(|f| f.as_str()).collect();
    if !missing.is_empty() {
        return Err(format!("rate_limits: no limit for {}", missing.join(", ")));
    }
    match limits.iter().find(|(_, l)| l.max == 0) {
        Some((f, _)) => Err(format!("rate_limits.{f}: max must be at least 1")),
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

/// A feature's limiter and what it counts by.
type Keyed<St> = (KeySpec, Limiter<SlidingWindow, St>);

/// Every feature's limiter, built from `[rate_limits]`. Cheap to clone.
///
/// Sliding windows: a fixed window lets `2 * max` through across a boundary, too loose
/// for login and 2FA. Counts live in a [`throttle::Store`]: in memory for now (one
/// instance, reset on restart). Several instances would plug in a shared store (a Postgres
/// table) that passes [`contract`]; nothing here or in callers changes.
pub struct RateLimiter<St = MemoryStore> {
    limits: Arc<HashMap<Feature, Keyed<St>>>,
    windows: Arc<HashMap<Feature, (u64, Duration)>>,
    store: Arc<dyn Fn() -> St + Send + Sync>,
}

impl<St> Clone for RateLimiter<St> {
    fn clone(&self) -> Self {
        Self { limits: self.limits.clone(), windows: self.windows.clone(), store: self.store.clone() }
    }
}

impl RateLimiter {
    /// Build a limiter per feature, counting in memory. Fails like [`check`] on missing or
    /// zero limits.
    pub fn new(cfg: &RateLimits) -> Result<Self, AppError> {
        Self::with_store(cfg, MemoryStore::new)
    }
}

impl<St: Store> RateLimiter<St> {
    /// Build a limiter per feature, each counting in a store from `store`.
    pub fn with_store(cfg: &RateLimits, store: impl Fn() -> St + Send + Sync + 'static) -> Result<Self, AppError> {
        check(cfg).map_err(AppError::Config)?;
        let limits = cfg
            .iter()
            .map(|(&f, l)| (f, (l.by.clone(), Limiter::new(store(), SlidingWindow::new(l.max, l.per.duration())))))
            .collect();
        let windows = cfg.iter().map(|(&f, l)| (f, (l.max, l.per.duration()))).collect();
        Ok(Self { limits: Arc::new(limits), windows: Arc::new(windows), store: Arc::new(store) })
    }

    /// A limiter with `feature`'s window and max, for a toolkit crate that counts and keys
    /// hits itself (login: email and IP; two-factor: user and IP). Its `by` is not used.
    pub fn standalone(&self, feature: Feature) -> Option<Limiter<SlidingWindow, St>> {
        self.windows.get(&feature).map(|&(max, window)| Limiter::new((self.store)(), SlidingWindow::new(max, window)))
    }

    /// Count one hit of `feature` for `who`. Over the limit:
    /// [`AppError::TooManyRequests`], which answers `429` with `Retry-After`.
    pub async fn hit(&self, feature: Feature, who: &Subject<'_>) -> Result<(), AppError> {
        let (by, limiter) =
            self.limits.get(&feature).ok_or_else(|| AppError::RateLimit(format!("no limiter for {feature}")))?;
        let key = key(feature, by, who)?;
        let decision = limiter.hit(&key).await.map_err(|e| AppError::RateLimit(format!("{feature}: {e}")))?;
        if decision.allowed {
            Ok(())
        } else {
            tracing::warn!(%feature, "rate limited");
            Err(AppError::TooManyRequests { retry_after: decision.retry_after })
        }
    }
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

/// What a [`RateLimiter`] must do on any [`throttle::Store`]. A new store runs this in its
/// tests.
pub mod contract {
    use std::{net::IpAddr, time::Duration};

    use throttle::Store;

    use super::{Feature, KeySpec, Per, RateLimit, RateLimiter, RateLimits, Subject};
    use crate::error::AppError;

    fn ip(last: u8) -> Option<IpAddr> {
        Some(IpAddr::from([10, 0, 0, last]))
    }

    /// Denies past `max` with a `Retry-After`, counts keys and features apart, folds email
    /// case, and never passes a hit missing a key part.
    ///
    /// # Panics
    /// When the limiter breaks the contract on this store.
    pub async fn run<St: Store>(store: impl Fn() -> St + Clone + Send + Sync + 'static) {
        let limiter = |max: u64, by: &str| {
            let spec = KeySpec::try_from(by.to_owned()).expect("spec");
            let cfg: RateLimits =
                Feature::ALL.iter().map(|&f| (f, RateLimit { per: Per::Minute, max, by: spec.clone() })).collect();
            RateLimiter::with_store(&cfg, store.clone()).expect("limiter")
        };

        let l = limiter(2, "ip");
        let who = Subject { ip: ip(1), ..Subject::default() };
        l.hit(Feature::Join, &who).await.expect("1st");
        l.hit(Feature::Join, &who).await.expect("2nd");
        match l.hit(Feature::Join, &who).await {
            Err(AppError::TooManyRequests { retry_after }) => assert!(retry_after > Duration::ZERO),
            other => panic!("expected 429, got {other:?}"),
        }

        let l = limiter(1, "ip");
        let a = Subject { ip: ip(1), ..Subject::default() };
        let b = Subject { ip: ip(2), ..Subject::default() };
        l.hit(Feature::Join, &a).await.expect("a");
        l.hit(Feature::Join, &b).await.expect("other ip");
        l.hit(Feature::Ping, &a).await.expect("other feature");
        assert!(l.hit(Feature::Join, &a).await.is_err(), "keys and features are counted apart");

        let l = limiter(1, "ip+email");
        let who = |email| Subject { ip: ip(1), email: Some(email), ..Subject::default() };
        l.hit(Feature::Login, &who("Ada@Example.com")).await.expect("first");
        assert!(l.hit(Feature::Login, &who(" ada@example.com")).await.is_err(), "email is case-folded");

        let l = limiter(5, "ip+email");
        let err = l.hit(Feature::Login, &Subject { ip: ip(1), ..Subject::default() }).await;
        assert!(matches!(err, Err(AppError::RateLimit(m)) if m.contains("email")), "a missing part is an error");
    }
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

    #[tokio::test]
    async fn memory_store_passes_the_contract() {
        super::contract::run(MemoryStore::new).await;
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
