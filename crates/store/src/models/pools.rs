//! `pools`: a team's private WireGuard networks. Soft-deleted: every query goes through
//! [`super::alive`] unless it means to see deleted pools.

use domain::{
    access::AccessMode,
    ids::{MachineId, PoolId, PoolUuid, TeamId},
    pools::Pool,
    store::StoreError,
    time::Timestamp,
    types::{Port, Secs},
};
use laravel::model::{Column, model};

use super::{SoftDeletes, corrupt};

/// One row of `pools`.
#[model(table = "pools", route_key = "uuid")]
pub(crate) struct PoolRow {
    #[key]
    pub id: i64,
    pub uuid: PoolUuid,
    #[serde(skip)]
    pub team_id: TeamId,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub mesh_cidr: String,
    #[default]
    pub wg_port: i32,
    #[default]
    pub keepalive_secs: i64,
    #[serde(skip)]
    pub hub_machine_id: Option<MachineId>,
    #[default]
    pub access_mode: AccessMode,
    #[default]
    pub log_retention_days: i32,
    pub keys_rotated_at: Option<Timestamp>,
    pub created_at: laravel::time::Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletes for PoolRow {
    const DELETED_AT: Column<Self, Option<Timestamp>> = Self::deleted_at;
}

impl TryFrom<PoolRow> for Pool {
    type Error = StoreError;

    fn try_from(row: PoolRow) -> Result<Self, StoreError> {
        Ok(Self {
            id: PoolId(row.id),
            uuid: row.uuid,
            team_id: row.team_id,
            name: row.name,
            slug: row.slug.try_into().map_err(corrupt("pools.slug"))?,
            description: row.description,
            mesh_cidr: row.mesh_cidr.try_into().map_err(corrupt("pools.mesh_cidr"))?,
            wg_port: Port(row.wg_port.try_into().map_err(corrupt("pools.wg_port"))?),
            keepalive_secs: Secs(row.keepalive_secs.try_into().map_err(corrupt("pools.keepalive_secs"))?),
            hub_machine_id: row.hub_machine_id,
            access_mode: row.access_mode,
            log_retention_days: row.log_retention_days,
            keys_rotated_at: row.keys_rotated_at,
            created_at: row.created_at.into(),
            deleted_at: row.deleted_at,
        })
    }
}
