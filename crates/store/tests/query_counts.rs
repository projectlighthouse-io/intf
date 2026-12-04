//! The N+1 baseline: how many SQL statements each `domain::store` method sends, kept in
//! `crates/store/QUERY_COUNTS.md`. Fails when a method sends more than the file records.
//!
//! The statement counter is process-wide, so this file holds exactly one test, and only the
//! store call itself runs inside `count`. `INTF_WRITE_COUNTS=1` rewrites the current
//! driver's column instead of checking it.

mod common;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use common::{NOW, count, memory, new_machine, new_pool, settings, slug};
use domain::{
    access::{AccessMode, FirewallState, Protocol, RuleSpec, Selector},
    activity::{Activity, Actor, NewActivity},
    alerts::{AlertKind, ChannelKind, DeliveryEvent, NewDelivery, NewNotification, NotificationTone, RuleSettings},
    ids::{MachineId, PoolId, UserId},
    join::{JoinError, JoinErrorKind, JoinStep, JoinTokenKind, NewJoinToken, StepStatus},
    logs::{LogLevel, LogQuery, LogSourceKind, NewLogLine},
    machines::{Arch, MachineEdit, MachineFacts, MachineStatus, Maintenance, PresenceUpdate},
    mesh::{DisconnectReason, LinkPath, MachineMetric, MachinePair, RollupSize, TerminalEndReason},
    rollouts::RolloutStatus,
    store::{
        AccessStore, ActivityStore, AgentConnectionStore, AlertStore, JoinAttemptStore, JoinTokenStore, LogStore,
        MachineStore, MaintenanceStore, MeshLinkStore, MetricsStore, NewChannel, NotificationStore, PingStore,
        PoolStore, RolloutStore, TeamStore, TerminalStore,
    },
    time::Timestamp,
    types::{Bytes, Millis, Secs, TokenHash, TokenPrefix},
};

/// Methods the scenario can't call, with why. Listed in the file instead of a count.
const NOT_DRIVEN: &[(&str, &str)] = &[];

const HEADER: &str = "# Query counts

How many SQL statements each `domain::store` method sends, per driver: the N+1 baseline.
`tests/query_counts.rs` calls every method once in a realistic pool (four machines with
labels, presence and facts, several tokens, rules, channels, deliveries, log lines...) and
fails when a method sends more statements than recorded here.

A statement is one `sqlx::query` log event: every query, plus transaction statements where
sqlx logs them. A write-locked transaction (`models::write_lock`) adds its lock on both
drivers: a no-op `UPDATE` on SQLite, `PG_ADVISORY_XACT_LOCK` on Postgres. On SQLite sqlx logs
neither `BEGIN` nor `COMMIT`; on Postgres it logs one transaction statement, which is most of
the difference between the columns.

Regenerate a column after a change that is meant to alter it:

```sh
INTF_WRITE_COUNTS=1 cargo test -p store --test query_counts
INTF_WRITE_COUNTS=1 TEST_DATABASE_URL=postgres://intf@127.0.0.1:5432/intf_test \\
  cargo test -p store --test query_counts
```
";

fn at(secs: i64) -> Timestamp {
    Timestamp(NOW.0 + secs)
}

/// Statement counts by `Trait::method`.
#[derive(Default)]
struct Counts(HashMap<&'static str, usize>);

impl Counts {
    fn add(&mut self, method: &'static str, n: usize) {
        assert!(self.0.insert(method, n).is_none(), "{method} counted twice");
    }
}

/// Run one store call under the counter, record its count and expect it succeeded.
macro_rules! counted {
    ($counts:ident, $method:literal, $call:expr) => {{
        let (out, n) = count($call).await;
        $counts.add($method, n);
        out.expect($method)
    }};
}

fn token(pool: PoolId, user: UserId, seed: u8) -> NewJoinToken {
    NewJoinToken {
        pool_id: pool,
        name: format!("token {seed}"),
        prefix: TokenPrefix("join_r8Vn".into()),
        token_hash: TokenHash(vec![seed; 32]),
        kind: JoinTokenKind::Reusable,
        max_uses: 10,
        default_labels: vec![slug("home")],
        expires_at: at(3600),
        created_by: user,
    }
}

fn presence() -> PresenceUpdate {
    PresenceUpdate {
        wg_endpoint: Some("81.2.3.4:41641".parse().expect("endpoint")),
        public_ip: Some("81.2.3.4".parse().expect("ip")),
        behind_nat: false,
        last_handshake_at: Some(NOW),
    }
}

fn facts(machine: MachineId) -> MachineFacts {
    MachineFacts {
        machine_id: machine,
        arch: Some(Arch::Aarch64),
        os: Some("Debian 12".into()),
        kernel: Some("6.1.0".into()),
        agent_version: Some("0.4.1".parse().expect("version")),
        cpu_cores: Some(4),
        memory_bytes: Some(Bytes(8 << 30)),
        disk_bytes: None,
        terminal_users: sqlx::types::Json(vec!["sam".into()]),
        reported_at: NOW,
        booted_at: Some(at(-600)),
    }
}

fn metric(machine: MachineId, recorded_at: i64) -> MachineMetric {
    MachineMetric {
        machine_id: machine,
        recorded_at: Timestamp(recorded_at),
        cpu_pct: Some(25.0),
        load_1m: Some(0.5),
        mem_used_bytes: Some(Bytes(1000)),
        disk_used_bytes: Some(Bytes(2000)),
        temp_c: None,
        swap_used_bytes: None,
        net_rx_bytes: Some(Bytes(100)),
        net_tx_bytes: Some(Bytes(50)),
    }
}

fn event(db: &common::Db, pool: PoolId, machine: MachineId, activity: Activity) -> NewActivity {
    NewActivity {
        team_id: db.team,
        pool_id: Some(pool),
        machine_id: Some(machine),
        actor: Actor::System,
        activity,
        ip: None,
    }
}

fn rule(name: &str, from: Selector) -> RuleSpec {
    RuleSpec {
        name: name.into(),
        from,
        to: Selector::Label(slug("db")),
        protocol: Protocol::Tcp,
        ports: vec!["22".parse().expect("port"), "5432".parse().expect("port")],
        enabled: true,
    }
}

fn line(secs: i64, level: LogLevel, message: &str) -> NewLogLine {
    NewLogLine { logged_at: at(secs), level, message: message.into() }
}

/// Another user, to notify several at once.
async fn new_user(db: &common::Db, name: &str) -> UserId {
    let email = format!("{}@example.com", name.to_ascii_lowercase());
    store::run!(&db.pool, |p| {
        sqlx::query_scalar("INSERT INTO users (uuid, name, email) VALUES ($1, $2, $3) RETURNING id")
            .bind(domain::ids::UserUuid::new())
            .bind(name)
            .bind(&email)
            .fetch_one(p)
            .await
    })
    .map(UserId)
    .expect("user")
}

#[allow(clippy::too_many_lines)] // one scenario, every method once
async fn scenario() -> Counts {
    let mut c = Counts::default();
    let db = memory().await;
    let s = &db.store;
    let (team, user) = (db.team, db.user);

    // TeamStore.
    counted!(c, "TeamStore::mesh_range", s.mesh_range(team));
    counted!(c, "TeamStore::current_team", s.current_team(user));
    counted!(c, "TeamStore::display_name", s.display_name(user));
    counted!(c, "TeamStore::ping", s.ping());

    // Pools: two others first, so slice finding and listings see several.
    s.create_pool(new_pool(team, "cloud"), NOW).await.expect("cloud");
    let lab = s.create_pool(new_pool(team, "lab"), NOW).await.expect("lab");
    let p = counted!(c, "PoolStore::create_pool", s.create_pool(new_pool(team, "home"), NOW));

    // Three machines with labels, presence and facts.
    let mut ms = Vec::new();
    for (n, name) in [(1, "a"), (2, "b"), (3, "c")] {
        let mut new = new_machine(p.id, name, n);
        new.labels = vec![slug("home"), slug("storage")];
        let m = s.add_machine(new, NOW).await.expect("machine");
        s.set_status(m.id, MachineStatus::Online, NOW).await.expect("online");
        s.record_presence(m.id, presence(), NOW).await.expect("presence");
        s.save_facts(facts(m.id)).await.expect("facts");
        ms.push(m);
    }
    let (a, b, cm) = (ms[0].clone(), ms[1].clone(), ms[2].clone());

    let mut new = new_machine(p.id, "d", 4);
    new.labels = vec![slug("home"), slug("db")];
    let d = counted!(c, "MachineStore::add_machine", s.add_machine(new, NOW));
    counted!(c, "MachineStore::machine", s.machine(p.id, a.uuid));
    counted!(c, "MachineStore::machines", s.machines(p.id));
    counted!(c, "MachineStore::mesh_ips", s.mesh_ips(p.id));
    counted!(c, "MachineStore::set_status", s.set_status(d.id, MachineStatus::Online, NOW));
    counted!(c, "MachineStore::record_presence", s.record_presence(d.id, presence(), NOW));
    counted!(c, "MachineStore::save_facts", s.save_facts(facts(d.id)));
    counted!(c, "MachineStore::find_machine", s.find_machine(a.uuid)).expect("found");
    let edit = MachineEdit {
        name: slug("d-db"),
        note: Some("attic".into()),
        location: Some("home".into()),
        labels: vec![slug("db"), slug("home"), slug("storage")],
    };
    counted!(c, "MachineStore::edit_machine", s.edit_machine(d.id, edit));
    counted!(c, "MachineStore::labels", s.labels(p.id));
    for m in [&a, &b, &cm] {
        s.set_agent_secret(m.id, &TokenHash(vec![u8::try_from(m.id.0).expect("small"); 32])).await.expect("secret");
    }
    let secret = TokenHash(vec![200; 32]);
    counted!(c, "MachineStore::set_agent_secret", s.set_agent_secret(d.id, &secret));
    counted!(c, "MachineStore::machine_by_agent_secret", s.machine_by_agent_secret(&secret)).expect("found");
    counted!(c, "MachineStore::facts", s.facts(a.id)).expect("facts");
    counted!(c, "MachineStore::pool_of", s.pool_of(a.id)).expect("pool");

    // Pool reads, with machines in place.
    counted!(c, "PoolStore::pool", s.pool(team, p.uuid));
    counted!(c, "PoolStore::find_pool", s.find_pool(p.uuid)).expect("found");
    counted!(c, "PoolStore::pool_by_id", s.pool_by_id(p.id)).expect("found");
    counted!(c, "PoolStore::live_pools", s.live_pools());
    counted!(c, "PoolStore::pools", s.pools(team));
    counted!(c, "PoolStore::update_pool", s.update_pool(p.id, settings("home")));
    counted!(c, "PoolStore::set_hub", s.set_hub(p.id, Some(a.id)));
    counted!(c, "PoolStore::delete_pool", s.delete_pool(lab.id, NOW));

    // Join tokens: two used ones, each joined by a machine, then a third.
    let mut steps_done = None;
    for (seed, m) in [(1, &a), (2, &b)] {
        let t = s.create_join_token(token(p.id, user, seed), NOW).await.expect("token");
        let attempt = s.start_attempt(t.id, None, NOW).await.expect("attempt");
        let mut steps = attempt.steps.0.clone();
        for step in &mut steps[..4] {
            step.status = StepStatus::Done;
        }
        steps[4].status = StepStatus::Running;
        s.update_attempt(attempt.id, Some(m.id), &steps, None).await.expect("progress");
        steps_done = Some(steps);
    }
    let steps = steps_done.expect("steps");
    let t = counted!(c, "JoinTokenStore::create_join_token", s.create_join_token(token(p.id, user, 3), NOW));
    counted!(c, "JoinTokenStore::find_join_token", s.find_join_token(&t.token_hash)).expect("found");
    counted!(c, "JoinTokenStore::join_token_uuid", s.join_token_uuid(t.id)).expect("found");
    counted!(c, "JoinTokenStore::find_join_token_by_uuid", s.find_join_token_by_uuid(t.uuid)).expect("found");
    counted!(c, "JoinTokenStore::set_token_labels", s.set_token_labels(t.id, &[slug("home"), slug("db")]));
    counted!(c, "JoinTokenStore::join_tokens", s.join_tokens(p.id));
    counted!(c, "JoinTokenStore::use_join_token", s.use_join_token(&t.token_hash, NOW)).expect("usable");

    // Join attempts.
    let ip = Some("81.2.3.4".parse().expect("ip"));
    let attempt = counted!(c, "JoinAttemptStore::start_attempt", s.start_attempt(t.id, ip, NOW));
    counted!(c, "JoinAttemptStore::token_attempt", s.token_attempt(t.id)).expect("found");
    counted!(c, "JoinAttemptStore::attempt", s.attempt(attempt.uuid)).expect("found");
    counted!(c, "JoinAttemptStore::update_attempt", s.update_attempt(attempt.id, Some(cm.id), &steps, None));
    counted!(c, "JoinAttemptStore::latest_attempt", s.latest_attempt(cm.id)).expect("found");
    let stalled = counted!(c, "JoinAttemptStore::stalled_attempts", s.stalled_attempts(at(1)));
    assert!(stalled.len() >= 3, "several stalled");
    let error = JoinError { step: JoinStep::Keys, at: NOW, kind: JoinErrorKind::TimedOut { after: Secs(30) } };
    assert!(counted!(c, "JoinAttemptStore::fail_attempt", s.fail_attempt(attempt.id, &steps, &error)));
    counted!(c, "JoinTokenStore::token_machines", s.token_machines(p.id));
    counted!(c, "JoinTokenStore::revoke_join_token", s.revoke_join_token(p.id, t.uuid, NOW));

    // Agent connections.
    for m in [&a, &b] {
        s.open_connection(m.id, None, None, NOW).await.expect("open");
    }
    let version = Some("0.4.1".parse().expect("version"));
    let conn = counted!(c, "AgentConnectionStore::open_connection", s.open_connection(cm.id, version, ip, NOW));
    counted!(c, "AgentConnectionStore::close_connection", s.close_connection(conn, DisconnectReason::NetworkLost, NOW));
    assert!(counted!(c, "AgentConnectionStore::is_connected", s.is_connected(a.id)));
    assert_eq!(counted!(c, "AgentConnectionStore::close_all_connections", s.close_all_connections(NOW)), 2);

    // Mesh links.
    let pair = |x: MachineId, y: MachineId| MachinePair::new(x, y).expect("pair");
    for (x, y) in [(a.id, b.id), (a.id, cm.id), (a.id, d.id)] {
        s.upsert_link(p.id, pair(x, y), LinkPath::Direct, Some(NOW), Bytes(1), Bytes(2), NOW).await.expect("link");
    }
    let bc = pair(b.id, cm.id);
    counted!(c, "MeshLinkStore::upsert_link", s.upsert_link(p.id, bc, LinkPath::ViaHub, None, Bytes(1), Bytes(2), NOW));
    counted!(c, "MeshLinkStore::set_latency", s.set_latency(bc, Millis(3.5)));
    counted!(c, "MeshLinkStore::links", s.links(p.id));

    // Metrics: samples across two minutes for every machine.
    for m in [&a, &b, &cm, &d] {
        for secs in [5, 35, 65] {
            s.record_metric(metric(m.id, NOW.0 + secs)).await.expect("metric");
        }
    }
    counted!(c, "MetricsStore::record_metric", s.record_metric(metric(a.id, NOW.0 + 95)));
    counted!(c, "MetricsStore::metrics", s.metrics(a.id, Timestamp(0)));
    let (from, to) = (NOW, at(3600));
    counted!(c, "MetricsStore::roll_up", s.roll_up(RollupSize::Minute, from, to));
    counted!(c, "MetricsStore::rollups", s.rollups(a.id, RollupSize::Minute, Timestamp(0)));
    counted!(c, "MetricsStore::prune_rollups", s.prune_rollups(RollupSize::Minute, at(60)));
    counted!(c, "MetricsStore::prune_metrics", s.prune_metrics(at(60)));

    // Pings: a few still running.
    for m in [&b, &cm] {
        s.start_ping(Some(a.id), m.id, user, 4, NOW).await.expect("ping");
    }
    let run = counted!(c, "PingStore::start_ping", s.start_ping(Some(a.id), d.id, user, 4, NOW));
    counted!(c, "PingStore::unanswered_pings", s.unanswered_pings(at(9), 5));
    let replies = [Some(2.0), None, Some(4.0), Some(3.0)];
    counted!(c, "PingStore::finish_ping", s.finish_ping(run.id, Some(a.id), &replies)).expect("finished");
    counted!(c, "PingStore::latest_ping", s.latest_ping(d.id)).expect("run");

    // Terminals.
    for m in [&a, &b] {
        s.open_terminal(m.id, user, "sam", NOW).await.expect("terminal");
    }
    let session = counted!(c, "TerminalStore::open_terminal", s.open_terminal(cm.id, user, "root", NOW));
    assert!(counted!(c, "TerminalStore::close_terminal", s.close_terminal(session.id, TerminalEndReason::Closed, NOW)));
    counted!(c, "TerminalStore::terminal", s.terminal(session.uuid)).expect("found");
    counted!(c, "TerminalStore::open_terminals", s.open_terminals(user));
    counted!(c, "TerminalStore::close_all_terminals", s.close_all_terminals(NOW));

    // Activity.
    for (i, m) in [&a, &b, &cm].into_iter().enumerate() {
        let new = event(&db, p.id, m.id, Activity::MachineOffline { last_handshake_at: Some(NOW) });
        s.record(new, at(i64::try_from(i).expect("small"))).await.expect("event");
    }
    let new = event(&db, p.id, a.id, Activity::MachineOffline { last_handshake_at: None });
    let ev = counted!(c, "ActivityStore::record", s.record(new, at(10)));
    counted!(c, "ActivityStore::pool_activity", s.pool_activity(p.id, None, 50));
    counted!(c, "ActivityStore::activity_event", s.activity_event(ev.uuid)).expect("found");
    counted!(c, "ActivityStore::remember_device", s.remember_device(user, "Firefox on macOS", NOW));
    counted!(c, "ActivityStore::latest_machine_event", s.latest_machine_event(a.id, "machine.offline")).expect("found");
    counted!(c, "ActivityStore::activity", s.activity(team, None, 50));

    // Access rules and firewall reports.
    counted!(c, "AccessStore::set_access_mode", s.set_access_mode(p.id, AccessMode::DefaultDeny));
    let first = s.create_access_rule(p.id, rule("from a", Selector::Machine(a.id)), user, NOW).await.expect("rule");
    s.create_access_rule(p.id, rule("from b", Selector::Machine(b.id)), user, NOW).await.expect("rule");
    let spec = rule("from home", Selector::Label(slug("home")));
    let r = counted!(c, "AccessStore::create_access_rule", s.create_access_rule(p.id, spec.clone(), user, NOW));
    counted!(c, "AccessStore::access_rules", s.access_rules(p.id));
    counted!(c, "AccessStore::access_rule", s.access_rule(p.id, r.uuid));
    counted!(
        c,
        "AccessStore::update_access_rule",
        s.update_access_rule(r.id, RuleSpec { enabled: false, ..spec }, at(5))
    );
    counted!(c, "AccessStore::delete_access_rule", s.delete_access_rule(first.id));
    let report = |m: MachineId| FirewallState {
        machine_id: m,
        rules_version: 2,
        applied_at: Some(NOW),
        error: None,
        dropped_packets: 3,
        updated_at: NOW,
    };
    for m in [&a, &b, &cm] {
        s.save_firewall_state(report(m.id)).await.expect("report");
    }
    counted!(c, "AccessStore::save_firewall_state", s.save_firewall_state(report(d.id)));
    counted!(c, "AccessStore::firewall_states", s.firewall_states(p.id));

    // Alerts: channels, rules (made once before counting), open alerts, deliveries.
    let channel = |name: &str| NewChannel {
        pool_id: p.id,
        kind: ChannelKind::Discord,
        name: name.into(),
        config: vec![1, 2, 3],
        created_by: user,
    };
    let old = s.create_alert_channel(channel("#old"), NOW).await.expect("channel");
    let ops = s.create_alert_channel(channel("#ops"), NOW).await.expect("channel");
    let ch = counted!(c, "AlertStore::create_alert_channel", s.create_alert_channel(channel("#homelab"), NOW));
    counted!(c, "AlertStore::alert_channels", s.alert_channels(p.id));
    counted!(c, "AlertStore::alert_channel", s.alert_channel(p.id, ch.uuid));
    counted!(c, "AlertStore::alert_channel_by_id", s.alert_channel_by_id(ch.id)).expect("found");
    s.alert_rules(p.id, AlertKind::defaults, NOW).await.expect("rules made");
    let rules = counted!(c, "AlertStore::alert_rules", s.alert_rules(p.id, AlertKind::defaults, NOW));
    let rule_id = rules[0].id;
    let settings =
        RuleSettings { enabled: true, threshold_pct: None, for_secs: 60, channels: vec![old.id, ops.id, ch.id] };
    counted!(c, "AlertStore::save_alert_rule", s.save_alert_rule(rule_id, settings, NOW));
    for m in [&a, &b] {
        assert!(s.open_alert(rule_id, m.id, NOW).await.expect("open"));
    }
    assert!(counted!(c, "AlertStore::open_alert", s.open_alert(rule_id, cm.id, NOW)));
    assert!(counted!(c, "AlertStore::close_alert", s.close_alert(rule_id, a.id, at(5))));
    counted!(c, "AlertStore::open_alerts", s.open_alerts(p.id));
    let delivery = |channel| NewDelivery {
        channel_id: channel,
        machine_id: Some(a.id),
        activity_event_id: Some(ev.id),
        event: DeliveryEvent::Opened,
        title: "a went offline".into(),
        body: "No handshake for 3 min".into(),
        link: None,
    };
    s.enqueue_delivery(delivery(old.id), NOW).await.expect("queue");
    s.enqueue_delivery(delivery(ops.id), NOW).await.expect("queue");
    counted!(c, "AlertStore::enqueue_delivery", s.enqueue_delivery(delivery(ch.id), NOW));
    let claimed = counted!(c, "AlertStore::claim_deliveries", s.claim_deliveries(NOW, 60, 10));
    assert_eq!(claimed.len(), 3, "every queued one");
    counted!(c, "AlertStore::delivery_sent", s.delivery_sent(claimed[0].id, at(1)));
    s.delivery_failed(claimed[1].id, "502", None, at(1)).await.expect("given up");
    counted!(c, "AlertStore::delivery_failed", s.delivery_failed(claimed[2].id, "502", None, at(1)));
    counted!(c, "AlertStore::delivered_to", s.delivered_to(ev.id));
    counted!(c, "AlertStore::failed_deliveries", s.failed_deliveries(p.id, 10));
    counted!(c, "AlertStore::delete_alert_channel", s.delete_alert_channel(old.id, NOW));

    // Notifications.
    let note = |title: &str| NewNotification {
        activity_event_id: Some(ev.id),
        title: title.into(),
        body: None,
        link: Some("/pools".into()),
        tone: NotificationTone::Warn,
    };
    let team_users = [user, new_user(&db, "Kim").await, new_user(&db, "Lee").await];
    s.notify(&team_users, note("one"), NOW).await.expect("one");
    s.notify(&team_users, note("two"), at(1)).await.expect("two");
    counted!(c, "NotificationStore::notify", s.notify(&team_users, note("three"), at(2)));
    counted!(c, "NotificationStore::notifications", s.notifications(user, None, 10));
    counted!(c, "NotificationStore::unread_notifications", s.unread_notifications(user));
    counted!(c, "NotificationStore::mark_read", s.mark_read(user, None, at(3)));

    // Logs.
    let nginx = s.create_log_source(a.id, LogSourceKind::JournaldUnit, "nginx.service", NOW).await.expect("nginx");
    s.create_log_source(a.id, LogSourceKind::File, "/var/log/syslog", NOW).await.expect("syslog");
    let sshd = counted!(
        c,
        "LogStore::create_log_source",
        s.create_log_source(a.id, LogSourceKind::JournaldUnit, "ssh.service", NOW)
    );
    counted!(c, "LogStore::log_sources", s.log_sources(a.id));
    s.append_logs(sshd.id, &[line(1, LogLevel::Notice, "Accepted publickey for sam")], 0, None).await.expect("ssh");
    let lines = [
        line(2, LogLevel::Info, "GET /index.html 200"),
        line(3, LogLevel::Error, "upstream timed out: 502 Bad Gateway"),
        line(4, LogLevel::Warning, "worker connections are not enough"),
    ];
    counted!(c, "LogStore::append_logs", s.append_logs(nginx.id, &lines, 2, None));
    counted!(c, "LogStore::logs", s.logs(a.id, &LogQuery { limit: 100, ..LogQuery::default() }));
    counted!(c, "LogStore::prune_logs", s.prune_logs(p.id, at(2)));
    counted!(c, "LogStore::delete_log_source", s.delete_log_source(sshd.id));

    // Rollouts.
    let all = [a.id, b.id, cm.id, d.id];
    assert_eq!(counted!(c, "RolloutStore::start_rollout", s.start_rollout("0.2.0", &all, user, NOW)), 4);
    counted!(c, "RolloutStore::active_rollout_steps", s.active_rollout_steps());
    counted!(c, "RolloutStore::rollout_steps", s.rollout_steps(p.id, "0.2.0"));
    let (pending, updating) = (RolloutStatus::Pending, RolloutStatus::Updating);
    assert!(counted!(
        c,
        "RolloutStore::move_rollout_step",
        s.move_rollout_step("0.2.0", a.id, pending, updating, None, at(5))
    ));
    assert_eq!(counted!(c, "RolloutStore::stop_rollout", s.stop_rollout("0.2.0", "stopped", at(5))), 3);

    // Maintenance: windows that have ended.
    let window = Maintenance { until: Some(at(3600)), note: Some("disk swap".into()), isolated: true };
    for m in [&a, &b] {
        s.set_maintenance(m.id, Some(window.clone()), NOW).await.expect("maintenance");
    }
    counted!(c, "MaintenanceStore::set_maintenance", s.set_maintenance(cm.id, Some(window), NOW));
    let ended = counted!(c, "MaintenanceStore::end_expired_maintenance", s.end_expired_maintenance(at(3600)));
    assert_eq!(ended.len(), 3);

    // Last: calls that take machines away.
    let stale = counted!(c, "MachineStore::mark_stale_offline", s.mark_stale_offline(at(1)));
    assert_eq!(stale.len(), 4, "every machine was online");
    let e = s.add_machine(new_machine(p.id, "e", 5), NOW).await.expect("e");
    counted!(c, "MachineStore::remove_machine", s.remove_machine(e.id, NOW));

    c
}

/// `Trait::method` for every method of every trait in `domain::store`, in source order.
fn methods() -> Vec<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../domain/src/store.rs");
    let src = std::fs::read_to_string(&path).expect("domain/src/store.rs");
    let (mut out, mut current) = (Vec::new(), None::<String>);
    for line in src.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("pub trait ") {
            current = rest.split([' ', '{', ':']).next().map(str::to_owned);
        } else if let (Some(t), Some(rest)) = (&current, line.strip_prefix("fn ")) {
            let name = rest.split(['(', '<']).next().expect("name");
            out.push(format!("{t}::{name}"));
        } else if line == "}" {
            current = None;
        }
    }
    assert!(out.len() > 100, "parsed only {} methods out of domain/src/store.rs", out.len());
    out
}

/// One row of the file: SQLite and Postgres counts, `None` when blank.
type Row = [Option<usize>; 2];

fn counts_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("QUERY_COUNTS.md")
}

fn read_counts() -> BTreeMap<String, Row> {
    let text = std::fs::read_to_string(counts_path()).unwrap_or_default();
    let mut rows = BTreeMap::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').map(str::trim).collect();
        if let [method, sqlite, postgres] = cells[..]
            && method.contains("::")
        {
            let method = method.trim_matches('`').to_owned();
            rows.insert(method, [sqlite.parse().ok(), postgres.parse().ok()]);
        }
    }
    rows
}

fn write_counts(methods: &[String], rows: &BTreeMap<String, Row>) {
    let cell = |n: Option<usize>| n.map_or_else(|| "-".to_owned(), |n| n.to_string());
    let mut out = format!("{HEADER}\n| Method | SQLite | Postgres |\n| --- | ---: | ---: |\n");
    for m in methods {
        let [sqlite, postgres] = rows.get(m).copied().unwrap_or_default();
        out.push_str(&format!("| `{m}` | {} | {} |\n", cell(sqlite), cell(postgres)));
    }
    if !NOT_DRIVEN.is_empty() {
        out.push_str("\nNot counted:\n\n");
        for (m, why) in NOT_DRIVEN {
            out.push_str(&format!("- `{m}`: {why}\n"));
        }
    }
    std::fs::write(counts_path(), out).expect("write QUERY_COUNTS.md");
}

#[laravel::test(app = common::memory_app)]
async fn no_store_method_sends_more_statements_than_recorded() {
    let (column, driver) = if common::postgres_url().is_some() { (1, "Postgres") } else { (0, "SQLite") };
    let counts = scenario().await.0;
    let methods = methods();

    let skipped: Vec<&str> = NOT_DRIVEN.iter().map(|(m, _)| *m).collect();
    let missing: Vec<&String> =
        methods.iter().filter(|m| !counts.contains_key(m.as_str()) && !skipped.contains(&m.as_str())).collect();
    assert!(missing.is_empty(), "store methods the scenario doesn't call: {missing:?}");
    let unknown: Vec<&&str> = counts.keys().filter(|k| !methods.iter().any(|m| m == *k)).collect();
    assert!(unknown.is_empty(), "counted methods not in domain::store: {unknown:?}");

    let mut rows = read_counts();
    if std::env::var("INTF_WRITE_COUNTS").is_ok_and(|v| v == "1") {
        for m in &methods {
            rows.entry(m.clone()).or_default()[column] = counts.get(m.as_str()).copied();
        }
        write_counts(&methods, &rows);
        return;
    }

    let (mut worse, mut better) = (Vec::new(), Vec::new());
    for m in methods.iter().filter(|m| !skipped.contains(&m.as_str())) {
        let now = counts[m.as_str()];
        match rows.get(m).and_then(|r| r[column]) {
            None => worse.push(format!("{m}: {now} statements, none recorded")),
            Some(was) if now > was => worse.push(format!("{m}: {was} -> {now}")),
            Some(was) if now < was => better.push(format!("{m}: {was} -> {now}")),
            Some(_) => {}
        }
    }
    if !better.is_empty() {
        println!(
            "{driver}: fewer statements than recorded (regenerate with INTF_WRITE_COUNTS=1):\n  {}",
            better.join("\n  ")
        );
    }
    assert!(
        worse.is_empty(),
        "{driver}: store methods send more statements than QUERY_COUNTS.md records:\n  {}",
        worse.join("\n  ")
    );
}
