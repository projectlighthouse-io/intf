//! The WireGuard seam. The agent codes to [`WireGuard`] and gets a [`Driver`] from its
//! config: `linux` drives the kernel module with `ip` and `wg`; `macos` runs
//! `wireguard-go`; `fake` keeps state in memory (tests, never production).

mod driver;
pub mod fake;
mod keys;
pub mod linux;
pub mod macos;

use std::future::Future;

pub use driver::{Driver, DriverName, UnknownDriver};
pub use keys::{KeyError, PrivateKey, PublicKey};

/// A WireGuard failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A command failed; its stderr says why.
    #[error("`{command}` failed: {stderr}")]
    Command {
        /// What ran.
        command: String,
        /// What it said.
        stderr: String,
    },
    /// A command couldn't start (missing `wg`, no permission).
    #[error("running `{command}`: {source}")]
    Spawn {
        /// What should have run.
        command: String,
        /// Why it didn't.
        source: std::io::Error,
    },
    /// `wg show` printed something we don't understand.
    #[error("unexpected `wg show` output: {0}")]
    Parse(String),
}

/// A WireGuard interface the agent manages.
pub trait WireGuard: Send + Sync {
    /// Make the interface match `config`: key, port, address, peers. Idempotent; peers
    /// not in `config` are dropped.
    fn apply(&self, key: &PrivateKey, config: &proto::Config) -> impl Future<Output = Result<(), Error>> + Send;

    /// What WireGuard knows about each peer.
    fn status(&self) -> impl Future<Output = Result<Vec<proto::PeerStatus>, Error>> + Send;

    /// Remove the interface.
    fn down(&self) -> impl Future<Output = Result<(), Error>> + Send;
}
