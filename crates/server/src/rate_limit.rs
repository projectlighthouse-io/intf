//! Rate limits per feature (login, join, ping, ...), not per route: one feature can be
//! reached from several routes and must share one budget.

use std::{collections::BTreeMap, fmt, time::Duration};

use serde::Deserialize;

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
}

impl Feature {
    /// Every feature. Config must set a limit for each.
    pub const ALL: [Self; 9] = [
        Self::Login,
        Self::TwoFactor,
        Self::Register,
        Self::PasswordReset,
        Self::Join,
        Self::AgentConnect,
        Self::Ping,
        Self::TerminalOpen,
        Self::Api,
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
                    return Err(format!(
                        "unknown rate limit key `{other}`: use ip, email, user, machine, token"
                    ));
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
    let missing: Vec<&str> = Feature::ALL
        .iter()
        .filter(|f| !limits.contains_key(f))
        .map(|f| f.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!("rate_limits: no limit for {}", missing.join(", ")));
    }
    match limits.iter().find(|(_, l)| l.max == 0) {
        Some((f, _)) => Err(format!("rate_limits.{f}: max must be at least 1")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde::de::IntoDeserializer;

    use super::*;

    fn limit(max: u64) -> RateLimit {
        RateLimit {
            per: Per::Minute,
            max,
            by: KeySpec(vec![KeyPart::Ip]),
        }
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
