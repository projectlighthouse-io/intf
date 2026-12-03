use domain::{
    access::{AccessMode, AccessRule, FirewallState, PortRange, Protocol, RuleSpec, Selector, SelectorKind},
    ids::{AccessRuleId, AccessRuleUuid, MachineId, PoolId, UserId},
    store::{AccessStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
    types::Label,
};
use sqlx::types::Json;

use crate::{SqliteStore, db, one_row};

/// Every column `RuleRow` reads.
const RULE: &str = "id, uuid, pool_id, name, from_kind, from_machine_id, from_label, to_kind, to_machine_id, \
                    to_label, protocol, ports, enabled, created_by, created_at, updated_at";

/// An `access_rules` row, before its selectors are put back together.
#[derive(sqlx::FromRow)]
struct RuleRow {
    id: AccessRuleId,
    uuid: AccessRuleUuid,
    pool_id: PoolId,
    name: String,
    from_kind: SelectorKind,
    from_machine_id: Option<MachineId>,
    from_label: Option<Label>,
    to_kind: SelectorKind,
    to_machine_id: Option<MachineId>,
    to_label: Option<Label>,
    protocol: Protocol,
    ports: Json<Vec<PortRange>>,
    enabled: bool,
    created_by: UserId,
    created_at: Stamp,
    updated_at: Stamp,
}

impl TryFrom<RuleRow> for AccessRule {
    type Error = StoreError;

    fn try_from(r: RuleRow) -> Result<Self, StoreError> {
        let corrupt = || StoreError::Corrupt(format!("access rule {}: selector columns don't fit", r.id.0));
        let from = Selector::from_columns(r.from_kind, r.from_machine_id, r.from_label.clone()).ok_or_else(corrupt)?;
        let to = Selector::from_columns(r.to_kind, r.to_machine_id, r.to_label.clone()).ok_or_else(corrupt)?;
        Ok(Self {
            id: r.id,
            uuid: r.uuid,
            pool_id: r.pool_id,
            name: r.name,
            from,
            to,
            protocol: r.protocol,
            ports: r.ports.0,
            enabled: r.enabled,
            created_by: r.created_by,
            created_at: r.created_at.0,
            updated_at: r.updated_at.0,
        })
    }
}

impl AccessStore for SqliteStore {
    async fn set_access_mode(&self, pool: PoolId, mode: AccessMode) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query("UPDATE pools SET access_mode = $1 WHERE id = $2 AND deleted_at IS NULL")
                .bind(mode)
                .bind(pool)
                .execute(p)
                .await
                .map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn access_rules(&self, pool: PoolId) -> StoreResult<Vec<AccessRule>> {
        let rows: Vec<RuleRow> = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {RULE} \
             FROM access_rules \
             WHERE pool_id = $1 \
             ORDER BY id"
            )))
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })?;
        rows.into_iter().map(AccessRule::try_from).collect()
    }

    async fn access_rule(&self, pool: PoolId, uuid: AccessRuleUuid) -> StoreResult<AccessRule> {
        let row: RuleRow = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "SELECT {RULE} \
             FROM access_rules \
             WHERE uuid = $1 AND pool_id = $2"
            )))
            .bind(uuid)
            .bind(pool)
            .fetch_one(p)
            .await
            .map_err(db)
        })?;
        row.try_into()
    }

    async fn create_access_rule(
        &self,
        pool: PoolId,
        spec: RuleSpec,
        by: UserId,
        now: Timestamp,
    ) -> StoreResult<AccessRule> {
        let ports = spec.stored_ports();
        let (from_kind, from_machine, from_label) = spec.from.columns();
        let (to_kind, to_machine, to_label) = spec.to.columns();
        let row: RuleRow = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "INSERT INTO access_rules (uuid, pool_id, name, from_kind, from_machine_id, from_label, to_kind, \
                 to_machine_id, to_label, protocol, ports, enabled, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14) \
             RETURNING {RULE}"
            )))
            .bind(AccessRuleUuid::new())
            .bind(pool)
            .bind(&spec.name)
            .bind(from_kind)
            .bind(from_machine)
            .bind(&from_label)
            .bind(to_kind)
            .bind(to_machine)
            .bind(&to_label)
            .bind(spec.protocol)
            .bind(Json(&ports))
            .bind(spec.enabled)
            .bind(by)
            .bind(Stamp(now))
            .fetch_one(p)
            .await
            .map_err(db)
        })?;
        row.try_into()
    }

    async fn update_access_rule(&self, rule: AccessRuleId, spec: RuleSpec, now: Timestamp) -> StoreResult<AccessRule> {
        let ports = spec.stored_ports();
        let (from_kind, from_machine, from_label) = spec.from.columns();
        let (to_kind, to_machine, to_label) = spec.to.columns();
        let row: RuleRow = run!(&self.pool, |p| {
            sqlx::query_as(sqlx::AssertSqlSafe(&*format!(
                "UPDATE access_rules \
             SET name = $1, from_kind = $2, from_machine_id = $3, from_label = $4, to_kind = $5, \
                 to_machine_id = $6, to_label = $7, protocol = $8, ports = $9, enabled = $10, updated_at = $11 \
             WHERE id = $12 \
             RETURNING {RULE}"
            )))
            .bind(&spec.name)
            .bind(from_kind)
            .bind(from_machine)
            .bind(&from_label)
            .bind(to_kind)
            .bind(to_machine)
            .bind(&to_label)
            .bind(spec.protocol)
            .bind(Json(&ports))
            .bind(spec.enabled)
            .bind(Stamp(now))
            .bind(rule)
            .fetch_one(p)
            .await
            .map_err(db)
        })?;
        row.try_into()
    }

    async fn delete_access_rule(&self, rule: AccessRuleId) -> StoreResult<()> {
        run!(&self.pool, |p| {
            let done = sqlx::query("DELETE FROM access_rules WHERE id = $1").bind(rule).execute(p).await.map_err(db)?;
            one_row(done.rows_affected())
        })
    }

    async fn save_firewall_state(&self, s: FirewallState) -> StoreResult<()> {
        run!(&self.pool, |p| {
            sqlx::query(
                "INSERT INTO firewall_states (machine_id, rules_version, applied_at, error, dropped_packets, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (machine_id) DO UPDATE SET rules_version = $2, applied_at = $3, error = $4, \
                 dropped_packets = $5, updated_at = $6",
            )
            .bind(s.machine_id)
            .bind(s.rules_version)
            .bind(s.applied_at)
            .bind(&s.error)
            .bind(s.dropped_packets)
            .bind(Stamp(s.updated_at))
            .execute(p)
            .await
            .map(drop)
            .map_err(db)
        })
    }

    async fn firewall_states(&self, pool: PoolId) -> StoreResult<Vec<FirewallState>> {
        run!(&self.pool, |p| {
            sqlx::query_as(
                "SELECT f.machine_id, f.rules_version, f.applied_at, f.error, f.dropped_packets, f.updated_at \
             FROM firewall_states f \
             JOIN machines m ON m.id = f.machine_id \
             WHERE m.pool_id = $1 AND m.removed_at IS NULL \
             ORDER BY f.machine_id",
            )
            .bind(pool)
            .fetch_all(p)
            .await
            .map_err(db)
        })
    }
}
