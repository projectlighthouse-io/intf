//! Leases: "only one instance runs this". Background jobs (the agent watch, backups) take
//! their lease for each pass and skip the pass when someone else holds it.
//!
//! One implementation for now, in-process, because the panel runs as one instance. Several
//! instances would add one backed by a `leases` table (a row with an expiry, renewed), and
//! it must pass [`contract`]. Callers only see [`Lease`].

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
};

/// A lease could not be checked (the backing store is down). The pass is skipped.
#[derive(Debug, thiserror::Error)]
#[error("lease: {0}")]
pub struct LeaseError(pub String);

/// Named, exclusive leases.
pub trait Lease: Clone + Send + Sync + 'static {
    /// Proof of holding a lease. Dropping it releases the lease.
    type Held: Send;

    /// Take `name` if nobody holds it. `None`: someone else does.
    fn try_acquire(&self, name: &'static str) -> impl Future<Output = Result<Option<Self::Held>, LeaseError>> + Send;
}

/// Leases inside this process: granted unless this process already holds that name.
#[derive(Clone, Default)]
pub struct LocalLease(Arc<Mutex<HashSet<&'static str>>>);

/// A [`LocalLease`] being held.
pub struct LocalHeld {
    name: &'static str,
    held: Arc<Mutex<HashSet<&'static str>>>,
}

impl Drop for LocalHeld {
    fn drop(&mut self) {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).remove(self.name);
    }
}

impl Lease for LocalLease {
    type Held = LocalHeld;

    async fn try_acquire(&self, name: &'static str) -> Result<Option<LocalHeld>, LeaseError> {
        let fresh = self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(name);
        Ok(fresh.then(|| LocalHeld { name, held: self.0.clone() }))
    }
}

/// What every [`Lease`] must do. A new implementation runs this in its tests.
pub mod contract {
    use super::Lease;

    /// One holder per name, released on drop, names independent.
    ///
    /// # Panics
    /// When `lease` breaks the contract.
    pub async fn run<L: Lease>(lease: L) {
        let first = lease.try_acquire("contract.a").await.expect("acquire").expect("free lease is granted");
        assert!(lease.try_acquire("contract.a").await.expect("acquire").is_none(), "held lease is not granted twice");
        assert!(lease.try_acquire("contract.b").await.expect("acquire").is_some(), "other names are independent");
        drop(first);
        assert!(lease.try_acquire("contract.a").await.expect("acquire").is_some(), "dropping releases the lease");
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn local_lease_passes_the_contract() {
        super::contract::run(super::LocalLease::default()).await;
    }
}
