//! Alerts end to end: the evaluator opens and closes an alert once, the worker sends it
//! to a webhook (signed) and retries failures, and the team gets it in the bell.

mod common;

use std::sync::{Arc, Mutex};

use common::TestApp;
use domain::{
    alerts::{AlertKind, ChannelKind, RuleSettings},
    ids::{PoolUuid, UserId},
    machines::{MachineKind, MachineStatus, NewMachine, PresenceUpdate},
    store::{AlertStore, MachineStore, NewChannel, NotificationStore, PoolStore},
    time::Timestamp,
};
use serde_json::json;
use server::alerts::{channels::ChannelConfig, deliver, evaluate, send};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A webhook receiver on 127.0.0.1: answers each request with `status` and keeps it.
#[derive(Clone, Default)]
struct Receiver {
    got: Arc<Mutex<Vec<(String, String)>>>,
    status: Arc<Mutex<u16>>,
}

impl Receiver {
    async fn start() -> (Self, String) {
        let r = Self { status: Arc::new(Mutex::new(200)), ..Self::default() };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let url = format!("http://{}/hook", listener.local_addr().expect("addr"));
        let me = r.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if body.len() >= len {
                            me.got.lock().expect("lock").push((head.to_owned(), body.to_owned()));
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let status = *me.status.lock().expect("lock");
                let _ = sock
                    .write_all(
                        format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes(),
                    )
                    .await;
            }
        });
        (r, url)
    }

    fn bodies(&self) -> Vec<serde_json::Value> {
        self.got.lock().expect("lock").iter().map(|(_, b)| serde_json::from_str(b).expect("json")).collect()
    }
}

#[tokio::test]
async fn offline_alert_opens_once_sends_signed_and_closes() {
    let t = TestApp::new().await;
    // Store calls and the evaluator run inside the application, as they do in `intf serve`.
    t.laravel
        .scope(async || {
            t.sam_with_team().await;
            let uuid = t.create_pool(json!({ "name": "home" })).await;
            let pool = t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await.expect("db").expect("pool");
            let new = NewMachine {
                pool_id: pool.id,
                name: "pi".parse().expect("name"),
                kind: MachineKind::Linux,
                wg_public_key: format!("{:0>42}A=", 1).parse().expect("key"),
                created_by: None,
                labels: vec![],
            };
            let m = t.app.store.add_machine(new, Timestamp::now()).await.expect("machine");

            let (rx, url) = Receiver::start().await;
            let config = ChannelConfig::Webhook { url, secret: "s3cret".into() };
            let channel = NewChannel {
                pool_id: pool.id,
                kind: ChannelKind::Webhook,
                name: "test".into(),
                config: config.seal(&*t.app.sealer).expect("seal"),
                created_by: UserId(1),
            };
            let channel = t.app.store.create_alert_channel(channel, Timestamp::now()).await.expect("channel");
            let now = Timestamp::now();
            let rules = t.app.store.alert_rules(pool.id, AlertKind::defaults, now).await.expect("rules");
            for kind in [AlertKind::MachineOffline, AlertKind::MachineOnline] {
                let rule = rules.iter().find(|r| r.kind == kind).expect("rule");
                let settings = RuleSettings {
                    enabled: true,
                    threshold_pct: None,
                    for_secs: rule.for_secs,
                    channels: vec![channel.id],
                };
                t.app.store.save_alert_rule(rule.id, settings, now).await.expect("save");
            }

            // Silent since 5 minutes ago, marked offline.
            let long_ago = Timestamp(now.0 - 300);
            t.app.store.set_status(m.id, MachineStatus::Online, long_ago).await.expect("online");
            let update =
                PresenceUpdate { wg_endpoint: None, public_ip: None, behind_nat: true, last_handshake_at: None };
            t.app.store.record_presence(m.id, update.clone(), long_ago).await.expect("presence");
            t.app.store.mark_stale_offline(Timestamp(now.0 - 60)).await.expect("offline");

            evaluate::tick(&t.app, now).await.expect("tick");
            evaluate::tick(&t.app, Timestamp(now.0 + 5)).await.expect("tick again");
            assert_eq!(deliver::pass(&t.app, Timestamp::now()).await.expect("pass"), 1, "opened once, sent once");
            let got = rx.bodies();
            assert_eq!((got[0]["event"].as_str(), got[0]["title"].as_str()), (Some("opened"), Some("pi went offline")));

            // The receiver can check the signature over the timestamp and the exact body.
            let (head, body) = rx.got.lock().expect("lock")[0].clone();
            let header = |name: &str| {
                head.lines()
                    .find_map(|l| {
                        l.split_once(':')
                            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                            .map(|(_, v)| v.trim().to_owned())
                    })
                    .expect("header")
            };
            let ts: i64 = header("x-intf-timestamp").parse().expect("timestamp");
            assert_eq!(header("x-intf-signature"), send::signature("s3cret", ts, body.as_bytes()));

            let sam = t.app.store.notifications(UserId(1), None, 10).await.expect("bell");
            assert_eq!(sam[0].title, "pi went offline");

            // Back online: closes once, through the "back online" rule.
            t.app.store.set_status(m.id, MachineStatus::Online, now).await.expect("online");
            evaluate::tick(&t.app, Timestamp(now.0 + 10)).await.expect("tick");
            evaluate::tick(&t.app, Timestamp(now.0 + 15)).await.expect("tick again");
            // The receiver fails this one: it's kept for a retry, not lost.
            *rx.status.lock().expect("lock") = 500;
            assert_eq!(deliver::pass(&t.app, Timestamp::now()).await.expect("pass"), 1);
            assert_eq!(rx.bodies()[1]["title"], "pi is back online");
            assert!(deliver::pass(&t.app, Timestamp::now()).await.expect("pass") == 0, "waits for its backoff");
            *rx.status.lock().expect("lock") = 200;
            assert_eq!(deliver::pass(&t.app, Timestamp(Timestamp::now().0 + 31)).await.expect("retry"), 1);
            assert_eq!(rx.bodies().len(), 3);
            assert!(t.app.store.failed_deliveries(pool.id, 10).await.expect("failed").is_empty());
        })
        .await;
}

#[tokio::test]
async fn private_targets_are_refused_when_not_allowed() {
    let t = TestApp::with(|c| c.alerts.allow_private_targets = false).await;
    let (_, url) = Receiver::start().await;
    let config = ChannelConfig::Webhook { url, secret: "s".into() };
    let m = send::Message { title: "t", body: "b", link: None, event: "test", id: "x" };
    let err = send::send(&t.app, &config, &m).await.expect_err("refused");
    assert!(err.contains("private"), "{err}");
}

#[tokio::test]
async fn alerts_page_channels_rules_test_and_the_bell() {
    use domain::alerts::{NewNotification, NotificationTone};
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let page_path = format!("/pools/{uuid}/settings/alerts");
    let page = t.visit(&page_path).await.json();
    assert_eq!(page["component"], "pools/alerts");
    assert_eq!(page["props"]["rules"].as_array().map(Vec::len), Some(AlertKind::ALL.len()));
    assert_eq!(page["props"]["rules"][0]["for_secs"], 180);
    assert_eq!(page["props"]["features"]["alerts"], true, "alerts are on");

    // Channels: checked per kind, a webhook's secret shown once.
    let channels = format!("/pools/{uuid}/alert-channels");
    let bad = t.post_json(&channels, json!({ "kind": "discord", "url": "https://example.com/hook" })).await;
    assert_eq!(bad.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    let (rx, url) = Receiver::start().await;
    assert!(
        t.post(&channels, json!({ "kind": "webhook", "url": url, "label": "test hook" })).await.status.is_redirection()
    );
    let page = t.visit(&page_path).await.json();
    let secret = page["props"]["created"]["secret"].as_str().expect("secret shown").to_owned();
    assert!(secret.starts_with("whsec_"));
    assert!(t.visit(&page_path).await.json()["props"]["created"].is_null(), "only once");
    let channel = page["props"]["channels"][0]["uuid"].as_str().expect("uuid").to_owned();
    assert_eq!(page["props"]["channels"][0]["name"], "test hook");

    // Rules: validated, then saved with the channel.
    let rule = format!("/pools/{uuid}/alert-rules/cpu_high");
    let res = t
        .request_json("PATCH", &rule, json!({ "enabled": true, "threshold_pct": 0, "for_secs": 60, "channels": [] }))
        .await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    let ok = json!({ "enabled": true, "threshold_pct": 80, "for_secs": 120, "channels": [channel] });
    assert!(t.request("PATCH", &rule, Some(ok)).await.status.is_redirection());
    let page = t.visit(&page_path).await.json();
    let cpu = page["props"]["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .find(|r| r["kind"] == "cpu_high")
        .expect("cpu")
        .clone();
    assert_eq!(
        (cpu["enabled"].as_bool(), cpu["threshold_pct"].as_f64(), cpu["for_secs"].as_i64()),
        (Some(true), Some(80.0), Some(120))
    );
    assert_eq!(cpu["channels"], json!([channel]));

    // Send test: sent now, signed, and the page says so.
    assert!(t.post(&format!("{channels}/{channel}/test"), json!({})).await.status.is_redirection());
    assert_eq!(rx.bodies()[0]["event"], "test");
    assert_eq!(t.visit(&page_path).await.json()["props"]["status"], "Test sent to test hook.");

    assert!(t.request("DELETE", &format!("{channels}/{channel}"), None).await.status.is_redirection());
    assert!(t.visit(&page_path).await.json()["props"]["channels"].as_array().expect("list").is_empty());

    // The bell: unread count on every page, the latest on request, mark read.
    let note = NewNotification {
        activity_event_id: None,
        title: "pi went offline".into(),
        body: None,
        link: Some("/".into()),
        tone: NotificationTone::Warn,
    };
    t.app.store.notify(&[UserId(1)], note, Timestamp::now()).await.expect("notify");
    let page = t.visit(&page_path).await.json();
    assert_eq!(page["props"]["unread_notifications"], 1);
    assert!(page["props"].get("notifications").is_none(), "only when asked for");
    let partial = t.visit_partial(&page_path, "pools/alerts", "notifications").await.json();
    assert_eq!(partial["props"]["notifications"][0]["title"], "pi went offline");
    assert!(t.post("/notifications/read", json!({})).await.status.is_redirection());
    assert_eq!(t.visit("/notifications").await.json()["props"]["unread_notifications"], 0);
    assert_eq!(t.visit("/notifications").await.json()["props"]["items"][0]["read"], true);
}
