//! Small value types. Each one checks its value on the way in (from a form, the agent or
//! the database), so the rest of the code can trust it.

use std::{fmt, net::SocketAddr, str::FromStr};

use serde::{Deserialize, Serialize};
use sqlx::{Decode, Encode, Type, encode::IsNull, error::BoxDynError};

/// A value that failed its check.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    /// Not a valid slug or label.
    #[error("must be 1-63 lowercase letters, digits or '-', not starting or ending with '-'")]
    Slug,
    /// Not a WireGuard public key.
    #[error("invalid WireGuard public key: expected 32 bytes, base64")]
    WgKey,
    /// Not an IP network such as 10.80.1.0/24.
    #[error("invalid network")]
    Cidr,
    /// Not an IP address.
    #[error("invalid IP address")]
    Ip,
    /// Not `ip:port`.
    #[error("invalid endpoint")]
    Endpoint,
    /// Not a semantic version such as 0.4.1.
    #[error("invalid version")]
    Version,
    /// Not a port or port range such as 22 or 8000-8100 (1-65535, low to high).
    #[error("invalid port range")]
    PortRange,
}

/// Store a type as `text` through its `Display` and `FromStr`. A malformed value read back
/// from the database is a decode error, never a silently wrong value.
macro_rules! text_column {
    ($($ty:ty),* $(,)?) => {$(
        impl<DB: sqlx::Database> Type<DB> for $ty
        where
            String: Type<DB>,
        {
            fn type_info() -> DB::TypeInfo {
                <String as Type<DB>>::type_info()
            }

            fn compatible(ty: &DB::TypeInfo) -> bool {
                <String as Type<DB>>::compatible(ty)
            }
        }

        impl<'q, DB: sqlx::Database> Encode<'q, DB> for $ty
        where
            String: Encode<'q, DB>,
        {
            fn encode_by_ref(
                &self,
                buf: &mut <DB as sqlx::Database>::ArgumentBuffer<'q>,
            ) -> Result<IsNull, BoxDynError> {
                <String as Encode<'q, DB>>::encode(self.to_string(), buf)
            }
        }

        impl<'r, DB: sqlx::Database> Decode<'r, DB> for $ty
        where
            &'r str: Decode<'r, DB>,
        {
            fn decode(value: <DB as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
                Ok(<&str as Decode<'r, DB>>::decode(value)?.parse::<Self>()?)
            }
        }
    )*};
}

/// Checked lowercase name: `[a-z0-9-]{1,63}`, no leading or trailing `-`. Valid as a DNS
/// label, so pool slugs and machine names double as hostnames (`pi-4.sam-home.intf`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ts_rs::TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string", export, export_to = "scalars.ts")]
pub struct Slug(String);

impl Slug {
    /// The slug text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Slug {
    /// A slug made from a display name: lowercase letters and digits, everything else
    /// one `-`, cut to 63. `"Sam's Home Lab"` → `sams-home-lab`. `pool` if nothing is left.
    pub fn from_name(name: &str) -> Self {
        let mut out = String::new();
        for c in name.chars().flat_map(char::to_lowercase) {
            if c.is_ascii_alphanumeric() {
                out.push(c);
            } else if c != '\'' && !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        }
        out.truncate(63);
        let out = out.trim_end_matches('-');
        Self(if out.is_empty() { "pool".to_owned() } else { out.to_owned() })
    }

    /// This slug with `-n` on the end, still within 63 characters: `home-2`.
    #[must_use]
    pub fn numbered(&self, n: u32) -> Self {
        let suffix = format!("-{n}");
        let keep = self.0.len().min(63 - suffix.len());
        Self(format!("{}{suffix}", self.0[..keep].trim_end_matches('-')))
    }
}

impl FromStr for Slug {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        let ok = (1..=63).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !s.starts_with('-')
            && !s.ends_with('-');
        if ok { Ok(Self(s.to_owned())) } else { Err(ParseError::Slug) }
    }
}

impl TryFrom<String> for Slug {
    type Error = ParseError;

    fn try_from(s: String) -> Result<Self, ParseError> {
        s.parse()
    }
}

impl From<Slug> for String {
    fn from(s: Slug) -> String {
        s.0
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A machine's name; also its mesh hostname, so slug rules apply.
pub type MachineName = Slug;

/// A machine label such as `home` or `storage`. Same rules as a slug.
pub type Label = Slug;

/// SHA-256 of a secret token. Tokens are shown once and only their hash is stored.
#[derive(Clone, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
pub struct TokenHash(pub Vec<u8>);

impl fmt::Debug for TokenHash {
    /// Never prints the hash: it would help someone matching leaked tokens.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenHash(…)")
    }
}

/// The visible start of a token, e.g. `join_r8Vn`, so people can tell tokens apart.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::Type, Serialize, Deserialize)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct TokenPrefix(pub String);

/// WireGuard public key: 32 bytes, standard base64 (44 characters ending in `=`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WgPublicKey(String);

impl FromStr for WgPublicKey {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        // 32 bytes is 43 base64 characters plus one `=`; the 43rd may only carry 4 bits.
        let b = s.as_bytes();
        let body_ok = b.len() == 44
            && b[43] == b'='
            && b[..43].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/')
            && b"AEIMQUYcgkosw048".contains(&b[42]);
        if body_ok { Ok(Self(s.to_owned())) } else { Err(ParseError::WgKey) }
    }
}

impl TryFrom<String> for WgPublicKey {
    type Error = ParseError;

    fn try_from(s: String) -> Result<Self, ParseError> {
        s.parse()
    }
}

impl From<WgPublicKey> for String {
    fn from(k: WgPublicKey) -> String {
        k.0
    }
}

impl fmt::Display for WgPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An IP network such as `10.80.1.0/24`, always in canonical form (host bits zero).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cidr(pub ipnet::IpNet);

impl FromStr for Cidr {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        let net: ipnet::IpNet = s.parse().map_err(|_| ParseError::Cidr)?;
        // `10.80.1.7/24` is a typo for a host, not a network: refuse it.
        if net.trunc() == net { Ok(Self(net)) } else { Err(ParseError::Cidr) }
    }
}

impl TryFrom<String> for Cidr {
    type Error = ParseError;

    fn try_from(s: String) -> Result<Self, ParseError> {
        s.parse()
    }
}

impl From<Cidr> for String {
    fn from(c: Cidr) -> String {
        c.0.to_string()
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One IP address (no prefix), stored as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IpAddress(pub std::net::IpAddr);

impl FromStr for IpAddress {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        s.parse().map(Self).map_err(|_| ParseError::Ip)
    }
}

impl fmt::Display for IpAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The `ip:port` a machine was last seen at, e.g. `81.2.3.4:41641`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Endpoint(pub SocketAddr);

impl FromStr for Endpoint {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        s.parse().map(Self).map_err(|_| ParseError::Endpoint)
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Agent version, e.g. `0.4.1`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentVersion(pub semver::Version);

impl FromStr for AgentVersion {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        s.parse().map(Self).map_err(|_| ParseError::Version)
    }
}

impl fmt::Display for AgentVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

text_column!(Slug, WgPublicKey, Cidr, IpAddress, Endpoint, AgentVersion);

/// Stores an unsigned newtype as a wider signed integer: Postgres has no unsigned types,
/// so `u16` and `u32` can't be bound there directly. Reading checks the range.
macro_rules! unsigned_column {
    ($ty:ident($inner:ty) as $wide:ty) => {
        impl<DB: sqlx::Database> sqlx::Type<DB> for $ty
        where
            $wide: sqlx::Type<DB>,
        {
            fn type_info() -> DB::TypeInfo {
                <$wide as sqlx::Type<DB>>::type_info()
            }

            fn compatible(ty: &DB::TypeInfo) -> bool {
                <$wide as sqlx::Type<DB>>::compatible(ty)
            }
        }

        impl<'q, DB: sqlx::Database> sqlx::Encode<'q, DB> for $ty
        where
            $wide: sqlx::Encode<'q, DB>,
        {
            fn encode_by_ref(
                &self,
                buf: &mut <DB as sqlx::Database>::ArgumentBuffer<'q>,
            ) -> Result<sqlx::encode::IsNull, sqlx::error::BoxDynError> {
                <$wide>::from(self.0).encode_by_ref(buf)
            }
        }

        impl<'r, DB: sqlx::Database> sqlx::Decode<'r, DB> for $ty
        where
            $wide: sqlx::Decode<'r, DB>,
        {
            fn decode(value: <DB as sqlx::Database>::ValueRef<'r>) -> Result<Self, sqlx::error::BoxDynError> {
                Ok(Self(<$inner>::try_from(<$wide>::decode(value)?)?))
            }
        }
    };
}

/// UDP port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Port(pub u16);

unsigned_column!(Port(u16) as i32);

impl Port {
    /// WireGuard's usual port.
    pub const WIREGUARD: Self = Self(51820);
}

/// A whole number of seconds, for settings like keepalive and timeouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secs(pub u32);

unsigned_column!(Secs(u32) as i64);

impl Secs {
    /// As a `Duration`.
    pub fn duration(self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.0))
    }
}

/// A byte count: memory, disk, traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, sqlx::Type, Serialize, Deserialize)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct Bytes(pub i64);

/// Milliseconds, e.g. a round-trip time.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, sqlx::Type, Serialize, Deserialize)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct Millis(pub f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        for ok in ["a", "pi-4", "sam-home", &"a".repeat(63)] {
            assert!(ok.parse::<Slug>().is_ok(), "{ok}");
        }
        for bad in ["", "-a", "a-", "Pi", "a_b", "a.b", &"a".repeat(64)] {
            assert!(bad.parse::<Slug>().is_err(), "{bad}");
        }
    }

    #[test]
    fn slugs_from_names() {
        assert_eq!(Slug::from_name("Sam's Home Lab").as_str(), "sams-home-lab");
        assert_eq!(Slug::from_name("  --Cloud / EU-1--").as_str(), "cloud-eu-1");
        assert_eq!(Slug::from_name("☃").as_str(), "pool");
        let long = Slug::from_name(&"a".repeat(80));
        assert_eq!(long.as_str().len(), 63);
        assert_eq!(long.numbered(12).as_str().len(), 63);
        assert!(long.numbered(12).as_str().ends_with("-12"));
        for s in ["Sam's Home Lab", "x", &"b-".repeat(40)] {
            assert!(Slug::from_name(s).as_str().parse::<Slug>().is_ok());
            assert!(Slug::from_name(s).numbered(3).as_str().parse::<Slug>().is_ok());
        }
    }

    #[test]
    fn wireguard_keys() {
        assert!("xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".parse::<WgPublicKey>().is_ok());
        assert!("xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8D=".parse::<WgPublicKey>().is_err(), "short");
        assert!("xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dh=".parse::<WgPublicKey>().is_err(), "stray bits");
        assert!("xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8D!=".parse::<WgPublicKey>().is_err(), "bad char");
    }

    #[test]
    fn cidr_must_be_a_network() {
        assert_eq!("10.80.1.0/24".parse::<Cidr>().map(|c| c.to_string()), Ok("10.80.1.0/24".into()));
        assert_eq!("10.80.1.7/24".parse::<Cidr>(), Err(ParseError::Cidr));
        assert!("nonsense".parse::<Cidr>().is_err());
    }
}
