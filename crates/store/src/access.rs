use crate::{
    SqliteStore,
    models::{self, AccessRule as Rule, FirewallState as Firewall},
    one_row,
};
use domain::{
    access::{AccessMode, AccessRule, FirewallState, RuleSpec},
    ids::{AccessRuleId, AccessRuleUuid, PoolId, UserId},
    store::{AccessStore, StoreError, StoreResult},
    time::Timestamp,
};
use laravel::{
    db::{self, col},
    model::Model,
};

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

    async fn update_access_rule(&self, rule: AccessRuleId, spec: RuleSpec, now: Timestamp) -> StoreResult<AccessRule> {
        self.in_app(async move {
            let ports = spec.stored_ports();
            let (from_kind, from_machine, from_label) = spec.from.columns();
            let (to_kind, to_machine, to_label) = spec.to.columns();
            // Update, then read the rule back in the same transaction: it writes first, so the
            // row stays locked until the read, and the read returns exactly this write.
            let row = db::transaction(async move |_| {
                let done = Rule::query()
                    .filter(Rule::id.eq(rule.0))
                    .update()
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
                    .updated_at(now.to_laravel())
                    .await?;
                if done == 0 {
                    return Ok(None);
                }
                Rule::query().find(rule.0).await
            })
            .await
            .map_err(models::db)?
            .ok_or(StoreError::NotFound)?;
            row.try_into()
        })
        .await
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
