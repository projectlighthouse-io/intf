//! Alert rules, channels, open alerts, the delivery queue and notifications against the
//! real schema.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    activity::{Activity, Actor, NewActivity},
    alerts::{
        AlertKind, ChannelKind, DeliveryEvent, DeliveryStatus, NewDelivery, NewNotification, NotificationTone,
        RuleSettings,
    },
    store::{ActivityStore, AlertStore, MachineStore, NewChannel, NotificationStore, PoolStore, StoreError},
    time::Timestamp,
};

fn at(secs: i64) -> Timestamp {
    Timestamp(NOW.0 + secs)
}

#[laravel::test(app = common::memory_app)]
async fn channels_and_rules() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let new = |name: &str| NewChannel {
        pool_id: p.id,
        kind: ChannelKind::Discord,
        name: name.into(),
        config: vec![1, 2, 3],
        created_by: db.user,
    };
    let discord = db.store.create_alert_channel(new("#homelab"), NOW).await.expect("channel");
    assert_eq!(discord.config, vec![1, 2, 3]);
    assert_eq!(db.store.alert_channel(p.id, discord.uuid).await.expect("one").name, "#homelab");

    let rules = db.store.alert_rules(p.id, AlertKind::defaults, NOW).await.expect("rules");
    assert_eq!(rules.len(), AlertKind::ALL.len(), "one per kind, made from the defaults");
    assert_eq!(rules[0].kind, AlertKind::MachineOffline);
    assert_eq!((rules[0].enabled, rules[0].for_secs), (true, 180));
    let cpu = rules.iter().find(|r| r.kind == AlertKind::CpuHigh).expect("cpu");
    let settings = RuleSettings { enabled: true, threshold_pct: Some(75.5), for_secs: 60, channels: vec![discord.id] };
    db.store.save_alert_rule(cpu.id, settings, NOW).await.expect("save");
    let rules = db.store.alert_rules(p.id, AlertKind::defaults, at(1)).await.expect("rules");
    let cpu = rules.iter().find(|r| r.kind == AlertKind::CpuHigh).expect("cpu");
    assert_eq!(
        (cpu.enabled, cpu.threshold_pct, cpu.for_secs, cpu.channels.clone()),
        (true, Some(75.5), 60, vec![discord.id])
    );
    assert_eq!(rules.len(), AlertKind::ALL.len(), "asking again makes nothing new");

    assert_eq!(
        db.store.alert_channel_by_id(discord.id).await.expect("db").map(|(c, d)| (c.uuid, d)),
        Some((discord.uuid, false))
    );
    assert_eq!(db.store.live_pools().await.expect("pools").len(), 1);
    db.store.delete_alert_channel(discord.id, NOW).await.expect("gone");
    assert_eq!(
        db.store.alert_channel_by_id(discord.id).await.expect("db").map(|(_, d)| d),
        Some(true),
        "kept, marked deleted"
    );
    assert!(db.store.alert_channels(p.id).await.expect("list").is_empty());
    assert!(matches!(db.store.alert_channel(p.id, discord.uuid).await, Err(StoreError::NotFound)));
    let rules = db.store.alert_rules(p.id, AlertKind::defaults, at(2)).await.expect("rules");
    assert!(rules.iter().all(|r| r.channels.is_empty()), "taken off every rule");
}

#[laravel::test(app = common::memory_app)]
async fn an_alert_opens_and_closes_once() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    let rule = db.store.alert_rules(p.id, AlertKind::defaults, NOW).await.expect("rules")[0].id;
    assert!(db.store.open_alert(rule, m.id, NOW).await.expect("open"));
    assert!(!db.store.open_alert(rule, m.id, at(5)).await.expect("open"), "already open");
    assert_eq!(db.store.open_alerts(p.id).await.expect("open"), vec![(rule, m.id, NOW)]);
    assert!(db.store.close_alert(rule, m.id, at(10)).await.expect("close"));
    assert!(!db.store.close_alert(rule, m.id, at(11)).await.expect("close"), "closed once");
    assert!(db.store.open_alerts(p.id).await.expect("open").is_empty());
    assert!(db.store.open_alert(rule, m.id, at(20)).await.expect("open"), "a new firing");
}

#[laravel::test(app = common::memory_app)]
async fn deliveries_are_claimed_once_retried_and_given_up() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "pi", 1), NOW).await.expect("pi");
    let ch = NewChannel {
        pool_id: p.id,
        kind: ChannelKind::Email,
        name: "sam@example.com".into(),
        config: vec![],
        created_by: db.user,
    };
    let ch = db.store.create_alert_channel(ch, NOW).await.expect("channel");
    let event = NewActivity {
        team_id: db.team,
        pool_id: Some(p.id),
        machine_id: Some(m.id),
        actor: Actor::System,
        activity: Activity::MachineOffline { last_handshake_at: None },
        ip: None,
    };
    let event = db.store.record(event, NOW).await.expect("event");
    let new = NewDelivery {
        channel_id: ch.id,
        machine_id: Some(m.id),
        activity_event_id: Some(event.id),
        event: DeliveryEvent::Opened,
        title: "pi went offline".into(),
        body: "No handshake for 3 min".into(),
        link: None,
    };
    db.store.enqueue_delivery(new, NOW).await.expect("queue");
    assert_eq!(db.store.delivered_to(event.id).await.expect("kinds"), vec![ChannelKind::Email]);
    assert_eq!(db.store.latest_machine_event(m.id, "machine.offline").await.expect("db"), Some(event.id));
    assert_eq!(db.store.latest_machine_event(m.id, "machine.online").await.expect("db"), None);

    let claimed = db.store.claim_deliveries(NOW, 60, 10).await.expect("claim");
    assert_eq!((claimed.len(), claimed[0].status, claimed[0].attempts), (1, DeliveryStatus::Sending, 1));
    assert!(db.store.claim_deliveries(NOW, 60, 10).await.expect("claim").is_empty(), "claimed once");
    // Its sender died: after the hold it can be claimed again.
    assert_eq!(db.store.claim_deliveries(at(61), 60, 10).await.expect("claim").len(), 1);

    let id = claimed[0].id;
    db.store.delivery_failed(id, "502", Some(at(120)), at(62)).await.expect("retry later");
    assert!(db.store.claim_deliveries(at(100), 60, 10).await.expect("claim").is_empty(), "not due yet");
    let again = db.store.claim_deliveries(at(120), 60, 10).await.expect("claim");
    assert_eq!(again[0].attempts, 3);
    db.store.delivery_failed(id, "502 again", None, at(121)).await.expect("give up");
    let failed = db.store.failed_deliveries(p.id, 10).await.expect("failed");
    assert_eq!((failed.len(), failed[0].last_error.as_deref()), (1, Some("502 again")));
    assert!(db.store.delivered_to(event.id).await.expect("kinds").is_empty(), "failures don't count as sent");
    let ch = db.store.alert_channel(p.id, ch.uuid).await.expect("channel");
    assert_eq!((ch.last_failed_at, ch.last_error.as_deref()), (Some(at(121)), Some("502 again")));

    let new = NewDelivery {
        channel_id: ch.id,
        machine_id: None,
        activity_event_id: None,
        event: DeliveryEvent::Test,
        title: "test".into(),
        body: String::new(),
        link: None,
    };
    db.store.enqueue_delivery(new, at(200)).await.expect("queue");
    let test = db.store.claim_deliveries(at(200), 60, 10).await.expect("claim");
    db.store.delivery_sent(test[0].id, at(201)).await.expect("sent");
    assert_eq!(db.store.alert_channel(p.id, ch.uuid).await.expect("channel").last_sent_at, Some(at(201)));
}

#[laravel::test(app = common::memory_app)]
async fn notifications_unread_and_read() {
    let db = memory().await;
    let new = |title: &str| NewNotification {
        activity_event_id: None,
        title: title.into(),
        body: None,
        link: Some("/pools".into()),
        tone: NotificationTone::Warn,
    };
    db.store.notify(&[db.user], new("one"), NOW).await.expect("one");
    db.store.notify(&[db.user], new("two"), at(1)).await.expect("two");
    db.store.notify(&[db.user], new("three"), at(2)).await.expect("three");
    assert_eq!(db.store.unread_notifications(db.user).await.expect("count"), 3);
    let all = db.store.notifications(db.user, None, 10).await.expect("list");
    assert_eq!(all.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["three", "two", "one"]);
    let older = db.store.notifications(db.user, Some(all[0].uuid), 1).await.expect("page");
    assert_eq!(older[0].title, "two");
    db.store.mark_read(db.user, Some(all[0].uuid), at(3)).await.expect("read one");
    assert_eq!(db.store.unread_notifications(db.user).await.expect("count"), 2);
    db.store.mark_read(db.user, None, at(4)).await.expect("read all");
    assert_eq!(db.store.unread_notifications(db.user).await.expect("count"), 0);
    assert_eq!(db.store.notifications(db.user, None, 10).await.expect("list")[0].tone, NotificationTone::Warn);

    use domain::store::ActivityStore;
    assert_eq!(
        db.store.remember_device(db.user, "Firefox on macOS", NOW).await.expect("db"),
        (true, true),
        "the first one"
    );
    assert_eq!(db.store.remember_device(db.user, "Firefox on macOS", NOW).await.expect("db"), (false, false));
    assert_eq!(db.store.remember_device(db.user, "Safari on iOS", NOW).await.expect("db"), (true, false), "a new one");
}
