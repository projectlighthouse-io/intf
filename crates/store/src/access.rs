use domain::{
    access::{AccessMode, AccessRule, FirewallState, PortRange, Protocol, RuleSpec, Selector, SelectorKind},
    ids::{AccessRuleId, AccessRuleUuid, MachineId, PoolId, UserId},
    store::{AccessStore, StoreError, StoreResult},
    time::{Stamp, Timestamp},
    types::Label,
};
use laravel::{
    db::{self, col},
    model::Model,
};
use sqlx::types::Json;

use crate::{
    SqliteStore,
    models::{self, AccessRule as Rule, FirewallState as Firewall},
    one_row,
};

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
        self.in_app(async move {
            let done = db::table("pools")
                .filter(col("id").eq(pool) & col("deleted_at").is_null())
                .update(db::values! { access_mode: mode })
                .await
                .map_err(models::db)?;
            one_row(done)
        })
        .await
    }

    async fn access_rules(&self, pool: PoolId) -> StoreResult<Vec<AccessRule>> {
        self.in_app(async move {
            let rows =
                Rule::query().filter(Rule::pool_id.eq(pool)).order_by(Rule::id).get().await.map_err(models::db)?;
            rows.into_iter().map(AccessRule::try_from).collect()
        })
        .await
    }

    async fn access_rule(&self, pool: PoolId, uuid: AccessRuleUuid) -> StoreResult<AccessRule> {
        self.in_app(async move {
            let row = Rule::query()
                .filter(Rule::uuid.eq(uuid) & Rule::pool_id.eq(pool))
                .first()
                .await
                .map_err(models::db)?
                .ok_or(StoreError::NotFound)?;
            row.try_into()
        })
        .await
    }

    async fn create_access_rule(
        &self,
        pool: PoolId,
        spec: RuleSpec,
        by: UserId,
        now: Timestamp,
    ) -> StoreResult<AccessRule> {
        self.in_app(async move {
            let ports = spec.stored_ports();
            let (from_kind, from_machine, from_label) = spec.from.columns();
            let (to_kind, to_machine, to_label) = spec.to.columns();
            let row = Rule::create()
                .uuid(AccessRuleUuid::new())
                .pool_id(pool)
                .name(spec.name)
                .from_kind(from_kind)
                .from_machine_id(from_machine)
                .from_label(from_label.map(|l| l.to_string()))
                .to_kind(to_kind)
                .to_machine_id(to_machine)
                .to_label(to_label.map(|l| l.to_string()))
                .protocol(spec.protocol)
                .ports(db::Json(ports))
                .enabled(spec.enabled)
                .created_by(by)
                .created_at(now.to_laravel())
                .updated_at(now.to_laravel())
                .await
                .map_err(models::db)?;
            row.try_into()
        })
        .await
    }

    // Raw (crates/store/RAW_SQL.md): `UPDATE ... RETURNING` is one statement; a model
    // update can't return the row, so it would take two.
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
            .map_err(crate::db)
        })?;
        row.try_into()
    }

    async fn delete_access_rule(&self, rule: AccessRuleId) -> StoreResult<()> {
        self.in_app(
            async move { one_row(Rule::query().filter(Rule::id.eq(rule.0)).delete().await.map_err(models::db)?) },
        )
        .await
    }

    async fn save_firewall_state(&self, s: FirewallState) -> StoreResult<()> {
        self.in_app(async move {
            db::table(Firewall::META.table)
                .upsert(
                    db::values! {
                        machine_id: s.machine_id,
                        rules_version: s.rules_version,
                        applied_at: s.applied_at,
                        error: s.error,
                        dropped_packets: s.dropped_packets,
                        updated_at: s.updated_at.to_laravel(),
                    },
                    ["machine_id"],
                    ["rules_version", "applied_at", "error", "dropped_packets", "updated_at"],
                )
                .await
                .map(drop)
                .map_err(models::db)
        })
        .await
    }

    async fn firewall_states(&self, pool: PoolId) -> StoreResult<Vec<FirewallState>> {
        self.in_app(async move {
            let machines =
                db::table("machines").select(["id"]).filter(col("pool_id").eq(pool) & col("removed_at").is_null());
            let rows = Firewall::query()
                .filter(Firewall::machine_id.is_in(machines))
                .order_by(Firewall::machine_id)
                .get()
                .await
                .map_err(models::db)?;
            Ok(rows.into_iter().map(FirewallState::from).collect())
        })
        .await
    }
}
