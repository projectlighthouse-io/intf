//! The upgrade to Laravel's conventions (`20261203000001`): a database migrated and filled the
//! way v0.2.0 stored rows (16-byte BLOB uuids on SQLite, unix-second `created_at`/`updated_at`)
//! is migrated, and every row reads back through the store, with the same uuids and times. The
//! same run covers `20261204000200`: the tables that had composite primary keys get an `id` for
//! every row, read back, and keep refusing duplicates of their old keys.

mod common;

use common::{NOW, key, memory_at, migrate};
use domain::{
    activity::{Activity, Actor},
    alerts::{AlertKind, DeliveryStatus},
    ids::{
        AccessRuleUuid, ActivityEventUuid, AlertChannelId, AlertChannelUuid, AlertRuleId, JoinAttemptUuid,
        JoinTokenUuid, MachineId, MachineUuid, PingRunUuid, PoolId, PoolUuid, TeamId, TerminalSessionUuid, UserId,
    },
    join::JoinAttempt,
    mesh::RollupSize,
    store::{
        AccessStore, ActivityStore, AlertStore, JoinAttemptStore, JoinTokenStore, LogStore, MachineStore,
        MeshLinkStore, MetricsStore, NotificationStore, PingStore, PoolStore, RolloutStore, TerminalStore,
    },
    time::Timestamp,
};
use sqlx::types::Json;
use store::{Pool, SqlStore};
use uuid::Uuid;

/// The last migration before the upgrade.
const BEFORE: i64 = 20261130000030;

/// `$sql` with `$binds`, as raw sqlx binds them: a `Uuid` is a 16-byte BLOB on SQLite and a
/// `UUID` on Postgres, an `i64` an integer, which is what v0.2.0 stored.
macro_rules! exec {
    ($pool:expr, $sql:expr $(, $b:expr)* $(,)?) => {
        store::run!($pool, |p| sqlx::query($sql)$(.bind($b))*.execute(p).await.map(drop)).expect($sql)
    };
}

fn at(secs: i64) -> i64 {
    NOW.0 + secs
}

/// The fixture inserts rows with explicit ids, which Postgres sequences don't see; a real
/// v0.2.0 database got its ids from the sequences. Move each `id` sequence past its table's
/// largest id, so rows added after the upgrade don't collide. SQLite needs nothing.
async fn advance_sequences(pool: &Pool) {
    let Pool::Postgres(pg) = pool else { return };
    sqlx::query(
        "DO $$ DECLARE t TEXT; s TEXT; BEGIN \
         FOR t IN SELECT table_name FROM information_schema.columns \
                  WHERE table_schema = 'public' AND column_name = 'id' LOOP \
           s := pg_get_serial_sequence(t, 'id'); \
           IF s IS NOT NULL THEN \
             EXECUTE FORMAT('SELECT SETVAL(%L, COALESCE((SELECT MAX(id) FROM %I), 0) + 1, FALSE)', s, t); \
           END IF; \
         END LOOP; END $$",
    )
    .execute(pg)
    .await
    .expect("advance sequences");
}

/// Rows in every table with a uuid or a Laravel-managed time, as v0.2.0 wrote them.
async fn fill(pool: &Pool, u: &Uuids) {
    exec!(pool, "INSERT INTO users (id, uuid, name, email) VALUES (1, $1, 'Sam', 'sam@example.com')", u.user);
    exec!(pool, "INSERT INTO teams (id, uuid, name) VALUES (1, $1, 'Lab')", Uuid::now_v7());
    exec!(
        pool,
        "INSERT INTO pools (id, uuid, team_id, name, slug, mesh_cidr, created_at) \
         VALUES (1, $1, 1, 'home', 'home', '10.80.1.0/24', $2)",
        u.pool,
        at(0)
    );
    for (id, uuid, name, created) in [(1, u.machine, "pi", at(1)), (2, Uuid::now_v7(), "nas", at(1))] {
        exec!(
            pool,
            "INSERT INTO machines (id, uuid, pool_id, name, kind, mesh_ip, wg_public_key, created_by, created_at) \
             VALUES ($1, $2, 1, $3, 'linux', $4, $5, 1, $6)",
            id,
            uuid,
            name,
            format!("10.80.1.{}", id + 1),
            key(u8::try_from(id).expect("small")).to_string(),
            created
        );
        exec!(pool, "INSERT INTO machine_presence (machine_id, updated_at) VALUES ($1, $2)", id, at(2));
    }
    exec!(pool, "INSERT INTO machine_labels (machine_id, label) VALUES (1, 'lab')");
    exec!(
        pool,
        "INSERT INTO join_tokens (id, uuid, pool_id, name, prefix, token_hash, expires_at, created_by, created_at) \
         VALUES (1, $1, 1, 'pi', 'join_', $2, $3, 1, $4)",
        u.token,
        vec![7_u8; 32],
        at(3600),
        at(3)
    );
    exec!(
        pool,
        "INSERT INTO join_attempts (id, uuid, join_token_id, machine_id, steps, created_at) \
         VALUES (1, $1, 1, 1, $2, $3)",
        u.attempt,
        Json(JoinAttempt::initial_steps()),
        at(4)
    );
    exec!(
        pool,
        "INSERT INTO mesh_links (pool_id, machine_a_id, machine_b_id, path, updated_at) VALUES (1, 1, 2, 'direct', $1)",
        at(5)
    );
    exec!(
        pool,
        "INSERT INTO ping_runs (uuid, to_machine_id, requested_by, sent, received, created_at) \
         VALUES ($1, 1, 1, 3, 0, $2)",
        u.ping,
        at(6)
    );
    exec!(
        pool,
        "INSERT INTO terminal_sessions (uuid, machine_id, user_id, unix_user, started_at) VALUES ($1, 1, 1, 'pi', $2)",
        u.terminal,
        at(6)
    );
    let (action, data) =
        Activity::MachineOffline { last_handshake_at: Some(NOW) }.to_columns().expect("activity columns");
    exec!(
        pool,
        "INSERT INTO activity_events (id, uuid, team_id, pool_id, machine_id, actor_kind, action, data, created_at) \
         VALUES (1, $1, 1, 1, 1, 'system', $2, $3, $4)",
        u.event,
        action,
        data,
        at(7)
    );
    exec!(
        pool,
        "INSERT INTO notifications (uuid, user_id, activity_event_id, title, created_at) VALUES ($1, 1, 1, 'pi is offline', $2)",
        u.notification,
        at(8)
    );
    exec!(
        pool,
        "INSERT INTO access_rules (uuid, pool_id, name, from_kind, to_kind, protocol, created_by, created_at, updated_at) \
         VALUES ($1, 1, 'ssh', 'any_machine', 'any_machine', 'tcp', 1, $2, $3)",
        u.rule,
        at(9),
        at(10)
    );
    exec!(pool, "INSERT INTO firewall_states (machine_id, rules_version, updated_at) VALUES (1, 42, $1)", at(11));
    exec!(
        pool,
        "INSERT INTO alert_channels (id, uuid, pool_id, kind, name, config, created_by, created_at) \
         VALUES (1, $1, 1, 'email', 'sam@example.com', $2, 1, $3)",
        u.channel,
        vec![1_u8, 2, 3],
        at(12)
    );
    exec!(
        pool,
        "INSERT INTO alert_rules (pool_id, kind, enabled, threshold_pct, for_secs, updated_at) \
         VALUES (1, 'cpu_high', $1, 75.0, 60, $2)",
        true,
        at(13)
    );
    exec!(
        pool,
        "INSERT INTO alert_deliveries (uuid, alert_channel_id, machine_id, activity_event_id, event, title, body, \
         status, attempts, next_attempt_at, created_at) \
         VALUES ($1, 1, 1, 1, 'opened', 'pi is offline', 'since now', 'failed', 5, $2, $3)",
        Uuid::now_v7(),
        at(14),
        at(14)
    );
    exec!(
        pool,
        "INSERT INTO log_sources (uuid, machine_id, kind, target, created_at) VALUES ($1, 1, 'file', '/var/log/syslog', $2)",
        u.log_source,
        at(15)
    );
    exec!(
        pool,
        "INSERT INTO agent_rollouts (version, machine_id, position, created_by, created_at) VALUES ('0.3.0', 1, 0, 1, $1)",
        at(16)
    );
    // The other tables that had composite primary keys (`20261204000200` gives them an `id`).
    exec!(
        pool,
        "INSERT INTO known_devices (user_id, device, first_seen_at) VALUES (1, 'Firefox on macOS', $1)",
        at(17)
    );
    exec!(pool, "INSERT INTO alert_rule_channels (alert_rule_id, alert_channel_id) VALUES (1, 1)");
    exec!(
        pool,
        "INSERT INTO alert_states (alert_rule_id, machine_id, opened_at, closed_at) VALUES (1, 1, $1, $2)",
        at(18),
        at(19)
    );
    exec!(pool, "INSERT INTO alert_states (alert_rule_id, machine_id, opened_at) VALUES (1, 1, $1)", at(20));
    for (machine, recorded) in [(1, at(21)), (1, at(22)), (2, at(21))] {
        exec!(
            pool,
            "INSERT INTO machine_metrics (machine_id, recorded_at, cpu_pct, net_rx_bytes) VALUES ($1, $2, 12.5, 100)",
            machine,
            recorded
        );
    }
    exec!(
        pool,
        "INSERT INTO metric_rollups (machine_id, size, bucket_at, cpu_avg, cpu_max) VALUES (1, 'minute', $1, 12.5, 20.0)",
        at(0) - at(0) % 60
    );
}

/// Rows in `table`, and the distinct non-null `id`s among them: equal when every row got an id.
async fn ids(pool: &Pool, table: &str) -> (i64, i64) {
    let sql = format!("SELECT COUNT(*), COUNT(DISTINCT id) FROM {table}");
    store::run!(pool, |p| sqlx::query_as(sqlx::AssertSqlSafe(sql)).fetch_one(p).await).expect("count ids")
}

/// The uuids written, to look the rows up by after the upgrade.
struct Uuids {
    user: Uuid,
    pool: Uuid,
    machine: Uuid,
    token: Uuid,
    attempt: Uuid,
    ping: Uuid,
    terminal: Uuid,
    event: Uuid,
    notification: Uuid,
    rule: Uuid,
    channel: Uuid,
    log_source: Uuid,
}

#[laravel::test(app = common::memory_app)]
async fn v0_2_0_rows_read_back_after_the_upgrade() {
    let pool = memory_at(BEFORE).await;
    let u = Uuids {
        user: Uuid::now_v7(),
        pool: Uuid::now_v7(),
        machine: Uuid::now_v7(),
        token: Uuid::now_v7(),
        attempt: Uuid::now_v7(),
        ping: Uuid::now_v7(),
        terminal: Uuid::now_v7(),
        event: Uuid::now_v7(),
        notification: Uuid::now_v7(),
        rule: Uuid::now_v7(),
        channel: Uuid::now_v7(),
        log_source: Uuid::now_v7(),
    };
    fill(&pool, &u).await;
    advance_sequences(&pool).await;
    migrate(&pool).await;
    let s = SqlStore::new(pool.clone());
    let t = |secs| Timestamp(at(secs));
    let (team, user, p, m) = (TeamId(1), UserId(1), PoolId(1), MachineId(1));

    // Uuids are text now (SQLite), and the same uuids.
    if let Pool::Sqlite(sqlite) = &pool {
        let stored: String =
            sqlx::query_scalar("SELECT uuid FROM pools WHERE id = 1").fetch_one(sqlite).await.expect("uuid");
        assert_eq!(stored, u.pool.hyphenated().to_string());
    }

    let home = s.pool(team, PoolUuid(u.pool)).await.expect("pool by uuid");
    assert_eq!((home.id, home.created_at), (p, t(0)));
    assert_eq!(s.find_pool(PoolUuid(u.pool)).await.expect("find").map(|f| f.id), Some(p));

    let pi = s.machine(p, MachineUuid(u.machine)).await.expect("machine by uuid");
    assert_eq!((pi.id, pi.created_at), (m, t(1)));
    let all = s.machines(p).await.expect("machines");
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|w| w.presence.updated_at == t(2)));
    assert_eq!(s.labels(p).await.expect("labels").len(), 1);

    let token = s.find_join_token_by_uuid(JoinTokenUuid(u.token)).await.expect("token").expect("found");
    assert_eq!(token.created_at, t(3));
    let joined = s.token_machines(p).await.expect("token machines");
    assert_eq!(joined.len(), 1);
    assert_eq!((joined[0].1, joined[0].3), (MachineUuid(u.machine), t(4)));
    let attempt = s.attempt(JoinAttemptUuid(u.attempt)).await.expect("attempt").expect("found");
    assert_eq!(attempt.created_at, t(4));

    let links = s.links(p).await.expect("links");
    assert_eq!((links[0].machine_a_id, links[0].machine_b_id, links[0].updated_at), (m, MachineId(2), t(5)));

    let ping = s.latest_ping(m).await.expect("ping").expect("found");
    assert_eq!((ping.uuid, ping.created_at), (PingRunUuid(u.ping), t(6)));
    // Unanswered once its 3 packets and the grace have passed.
    assert!(s.unanswered_pings(t(6 + 3 + 1), 2).await.expect("pings").is_empty());
    assert_eq!(s.unanswered_pings(t(6 + 3 + 2), 2).await.expect("pings").len(), 1);
    assert!(s.terminal(TerminalSessionUuid(u.terminal)).await.expect("terminal").is_some());

    let event = s.activity_event(ActivityEventUuid(u.event)).await.expect("event").expect("found");
    assert_eq!((event.actor, event.created_at), (Actor::System, t(7)));
    let notes = s.notifications(user, None, 10).await.expect("notifications");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].created_at, t(8));

    let rule = s.access_rule(p, AccessRuleUuid(u.rule)).await.expect("rule");
    assert_eq!((rule.created_at, rule.updated_at), (t(9), t(10)));
    let fw = s.firewall_states(p).await.expect("firewall");
    assert_eq!((fw[0].rules_version, fw[0].updated_at), (42, t(11)));

    let channel = s.alert_channel(p, AlertChannelUuid(u.channel)).await.expect("channel");
    assert_eq!((channel.config, channel.created_at), (vec![1, 2, 3], t(12)));
    let rules = s.alert_rules(p, AlertKind::defaults, NOW).await.expect("rules");
    let cpu = rules.iter().find(|r| r.kind == AlertKind::CpuHigh).expect("cpu rule");
    assert_eq!(cpu.threshold_pct, Some(75.0));
    let failed = s.failed_deliveries(p, 10).await.expect("deliveries");
    assert_eq!((failed[0].status, failed[0].created_at), (DeliveryStatus::Failed, t(14)));

    let sources = s.log_sources(m).await.expect("log sources");
    assert_eq!((sources[0].uuid.0, sources[0].created_at), (u.log_source, t(15)));
    assert_eq!(s.rollout_steps(p, "0.3.0").await.expect("rollout").len(), 1);

    // The tables that had composite keys (`20261204000200`): every row has its own id, and
    // reads back.
    for (table, rows) in [
        ("machine_labels", 1),
        ("known_devices", 1),
        ("alert_states", 2),
        ("agent_rollouts", 1),
        ("machine_metrics", 3),
        ("metric_rollups", 1),
    ] {
        assert_eq!(ids(&pool, table).await, (rows, rows), "{table}: a distinct id per row");
    }
    assert_eq!(cpu.channels, vec![AlertChannelId(1)]);
    let rule = AlertRuleId(1);
    assert_eq!(s.open_alerts(p).await.expect("open alerts"), vec![(rule, m, t(20))]);
    let samples = s.metrics(m, t(0)).await.expect("metrics");
    assert_eq!(samples.iter().map(|x| x.recorded_at).collect::<Vec<_>>(), vec![t(21), t(22)]);
    let minutes = s.rollups(m, RollupSize::Minute, Timestamp(0)).await.expect("rollups");
    assert_eq!(minutes.len(), 1);
    // A known browser is still known, a new one is new; neither is the first.
    assert_eq!(s.remember_device(user, "Firefox on macOS", t(30)).await.expect("device"), (false, false));
    assert_eq!(s.remember_device(user, "Safari on iOS", t(30)).await.expect("device"), (true, false));
    // New rows get new ids beside the old ones, and the old keys still refuse duplicates.
    assert!(s.close_alert(rule, m, t(31)).await.expect("close"));
    assert!(s.open_alert(rule, m, t(32)).await.expect("reopen"));
    assert!(!s.open_alert(rule, m, t(33)).await.expect("open twice"));
    let mut sample = samples[0].clone();
    s.record_metric(sample.clone()).await.expect("same second");
    sample.recorded_at = t(23);
    s.record_metric(sample).await.expect("next second");
    assert_eq!(s.metrics(m, t(0)).await.expect("metrics").len(), 3);
    assert_eq!(s.start_rollout("0.3.0", &[m, MachineId(2)], user, t(34)).await.expect("rollout again"), 1);
    for (table, rows) in [("known_devices", 2), ("alert_states", 3), ("machine_metrics", 4), ("agent_rollouts", 2)] {
        assert_eq!(ids(&pool, table).await, (rows, rows), "{table}: a distinct id per row");
    }

    // And new rows go in beside the old ones, in order.
    let new = domain::activity::NewActivity {
        team_id: team,
        pool_id: Some(p),
        machine_id: None,
        actor: Actor::System,
        activity: Activity::PoolCreated,
        ip: None,
    };
    let newer = s.record(new, t(100)).await;
    let page = s.pool_activity(p, None, 10).await.expect("activity");
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].id, newer.expect("record").id);
}
