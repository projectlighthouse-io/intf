//! The backend, chosen by name in config: `driver = "linux"` or `"fake"`.

use std::str::FromStr;

use crate::{Error, PrivateKey, WireGuard, fake::Fake, linux::Linux};

/// A WireGuard backend picked at runtime.
#[derive(Clone)]
pub enum Driver {
    /// The kernel module, through `ip` and `wg`. The only production driver.
    Linux(Linux),
    /// In memory; nothing reaches the network. For tests and trying the agent on a
    /// machine without WireGuard. Never in production.
    Fake(Fake),
}

/// The driver names config accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverName {
    /// `linux`.
    Linux,
    /// `fake`.
    Fake,
}

/// A driver name config doesn't know.
#[derive(Debug, thiserror::Error)]
#[error("unknown WireGuard driver `{0}`: use `linux` or `fake`")]
pub struct UnknownDriver(String);

impl FromStr for DriverName {
    type Err = UnknownDriver;

    fn from_str(s: &str) -> Result<Self, UnknownDriver> {
        match s.trim() {
            "linux" => Ok(Self::Linux),
            "fake" => Ok(Self::Fake),
            other => Err(UnknownDriver(other.to_owned())),
        }
    }
}

impl Driver {
    /// The driver config names.
    pub fn new(name: DriverName) -> Self {
        match name {
            DriverName::Linux => Self::Linux(Linux::new()),
            DriverName::Fake => Self::Fake(Fake::new()),
        }
    }

    /// Whether this driver touches the network. `false` for `fake`.
    pub fn is_real(&self) -> bool {
        matches!(self, Self::Linux(_))
    }
}

impl WireGuard for Driver {
    async fn apply(&self, key: &PrivateKey, config: &proto::Config) -> Result<(), Error> {
        match self {
            Self::Linux(d) => d.apply(key, config).await,
            Self::Fake(d) => d.apply(key, config).await,
        }
    }

    async fn status(&self) -> Result<Vec<proto::PeerStatus>, Error> {
        match self {
            Self::Linux(d) => d.status().await,
            Self::Fake(d) => d.status().await,
        }
    }

    async fn down(&self) -> Result<(), Error> {
        match self {
            Self::Linux(d) => d.down().await,
            Self::Fake(d) => d.down().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!("linux".parse::<DriverName>().ok(), Some(DriverName::Linux));
        assert_eq!(" fake ".parse::<DriverName>().ok(), Some(DriverName::Fake));
        assert!("wireguard-go".parse::<DriverName>().is_err());
        assert!(Driver::new(DriverName::Linux).is_real());
        assert!(!Driver::new(DriverName::Fake).is_real());
    }
}
