//! Pools: a team's private WireGuard network.

use crate::{
    ids::{MachineId, PoolId, PoolUuid, TeamId},
    time::Timestamp,
    types::{Cidr, Port, Secs, Slug},
};

/// A pool. Its machines share one WireGuard mesh in `mesh_cidr`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Pool {
    /// Internal id.
    pub id: PoolId,
    /// Public id.
    pub uuid: PoolUuid,
    /// Owning team.
    pub team_id: TeamId,
    /// Display name, e.g. "Sam's home".
    pub name: String,
    /// DNS label: machines are `<machine>.<slug>.intf`.
    pub slug: Slug,
    /// Free text.
    pub description: Option<String>,
    /// This pool's slice of the team's range, e.g. 10.80.1.0/24. Never overlaps another
    /// live pool in the team, so pools can be linked later.
    pub mesh_cidr: Cidr,
    /// WireGuard listen port.
    pub wg_port: Port,
    /// WireGuard persistent keepalive.
    pub keepalive_secs: Secs,
    /// The hub every machine peers with. Needs a public IP; `None` until one joins.
    pub hub_machine_id: Option<MachineId>,
    /// What happens to traffic no access rule mentions.
    pub access_mode: crate::access::AccessMode,
    /// Log lines older than this many days are deleted.
    pub log_retention_days: i32,
    /// Last WireGuard key rotation.
    pub keys_rotated_at: Option<Timestamp>,
    /// Created.
    #[sqlx(try_from = "crate::time::Stamp")]
    pub created_at: Timestamp,
    /// Soft-deleted.
    pub deleted_at: Option<Timestamp>,
}

/// A pool in the switcher: enough to list it, plus machine counts.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PoolSummary {
    /// Public id.
    pub uuid: PoolUuid,
    /// Display name.
    pub name: String,
    /// The pool's network.
    pub mesh_cidr: Cidr,
    /// Machines not removed.
    pub machine_count: i64,
    /// Of those, offline.
    pub offline_count: i64,
}

/// What it takes to create a pool. The store picks `mesh_cidr`.
#[derive(Debug, Clone)]
pub struct NewPool {
    /// Owning team.
    pub team_id: TeamId,
    /// Display name.
    pub name: String,
    /// DNS label, unique among the team's live pools.
    pub slug: Slug,
    /// Free text.
    pub description: Option<String>,
    /// Where its network comes from.
    pub network: PoolNetwork,
}

/// How a new pool gets its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolNetwork {
    /// The first free slice of this size in the team's range, e.g. 24 for a /24.
    Next {
        /// Prefix length of the slice.
        prefix_len: u8,
    },
    /// This network, if it overlaps no other live pool of the team. Check it with
    /// [`crate::ipam::check_pool_network`] first.
    Exactly(Cidr),
}

/// The editable settings of a pool.
#[derive(Debug, Clone)]
pub struct PoolSettings {
    /// Display name.
    pub name: String,
    /// DNS label, unique among the team's live pools.
    pub slug: Slug,
    /// Free text.
    pub description: Option<String>,
    /// WireGuard listen port.
    pub wg_port: Port,
    /// WireGuard persistent keepalive.
    pub keepalive_secs: Secs,
    /// Days log lines are kept, 1 to 365.
    pub log_retention_days: i32,
}
