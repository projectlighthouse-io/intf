//! An in-memory WireGuard for tests: remembers what was applied and reports handshakes
//! the test says happened.

use std::sync::{Arc, Mutex, PoisonError};

use crate::{Error, PrivateKey, WireGuard};

#[derive(Default)]
struct State {
    applied: Vec<proto::Config>,
    up: bool,
    handshake_at: Option<i64>,
}

/// Clones share state, so a test keeps one to inspect what the agent did.
#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<State>>);

impl Fake {
    /// A fresh interface, down.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every config applied, oldest first.
    pub fn applied(&self) -> Vec<proto::Config> {
        self.state().applied.clone()
    }

    /// Whether the interface is up.
    pub fn is_up(&self) -> bool {
        self.state().up
    }

    /// From now on every peer reports a handshake at `at` (unix seconds).
    pub fn handshake(&self, at: i64) {
        self.state().handshake_at = Some(at);
    }
}

impl WireGuard for Fake {
    async fn apply(&self, _: &PrivateKey, config: &proto::Config) -> Result<(), Error> {
        let mut s = self.state();
        s.applied.push(config.clone());
        s.up = true;
        Ok(())
    }

    async fn status(&self) -> Result<Vec<proto::PeerStatus>, Error> {
        let s = self.state();
        let peers = s.applied.last().map(|c| c.peers.clone()).unwrap_or_default();
        Ok(peers
            .into_iter()
            .map(|p| proto::PeerStatus {
                public_key: p.public_key,
                endpoint: p.endpoint,
                last_handshake: s.handshake_at,
                rx_bytes: 0,
                tx_bytes: 0,
            })
            .collect())
    }

    async fn down(&self) -> Result<(), Error> {
        self.state().up = false;
        Ok(())
    }
}
