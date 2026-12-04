//! Agents and the server together, in-process: real WebSockets on a local port, WireGuard
//! through the `fake` driver (picked by name, as config would).

mod common;

use std::{net::IpAddr, sync::Arc, time::Duration};

use agent::{JoinOptions, State};
use common::TestApp;
use domain::{
    activity::Activity,
    ids::PoolUuid,
    join::{JoinAttemptStatus, JoinErrorCode},
    machines::MachineStatus,
    store::{ActivityStore, JoinAttemptStore, JoinTokenStore, MachineStore, MeshLinkStore, PoolStore},
    time::Timestamp,
};
use serde_json::json;
use tokio::sync::oneshot;
use wg::{Driver, DriverName, fake::Fake};

const BEAT: Duration = Duration::from_millis(50);

/// A host on the `fake` driver, chosen by name as config would, allowing terminals for
/// `sam`; and a handle on its fake WireGuard.
fn fake() -> (agent::Host, Fake) {
    let host = agent::Host::new("fake".parse::<DriverName>().expect("driver"), vec!["sam".into()]);
    let Driver::Fake(wg) = &host.wg else { unreachable!("asked for fake") };
    let wg = wg.clone();
    (host, wg)
}

/// Seen from the server, every test agent comes from 127.0.0.1. Listing it as one of the
/// machine's own addresses means "public IP"; leaving it out means "behind NAT".
fn public() -> Vec<IpAddr> {
    vec!["127.0.0.1".parse().expect("ip")]
}

struct Setup {
    t: TestApp,
    server: String,
    pool: domain::pools::Pool,
}

impl Setup {
    async fn new() -> Self {
        let t = TestApp::new().await;
        t.sam_with_team().await;
        let uuid = t.create_pool(json!({ "name": "home" })).await;
        let server = t.listen().await;
        let pool = t
            .laravel
            .scope(async || t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await)
            .await
            .expect("db")
            .expect("pool");
        Self { t, server, pool }
    }

    async fn token(&self, max_uses: u32) -> String {
        let path = format!("/pools/{}/tokens", self.pool.uuid);
        self.t.post(&path, json!({ "name": "t", "max_uses": max_uses.to_string(), "expires_in_s": 900 })).await;
        let page = self.t.visit(&format!("/pools/{}/settings/tokens", self.pool.uuid)).await.json();
        page["props"]["created"]["secret"].as_str().expect("secret").to_owned()
    }

    fn opts(&self, token: &str, name: &str, addresses: Vec<IpAddr>) -> JoinOptions {
        JoinOptions {
            server: self.server.clone(),
            token: token.into(),
            name: name.into(),
            kind: proto::Kind::Linux,
            addresses,
        }
    }

    async fn machine(&self, name: &str) -> domain::machines::MachineWithPresence {
        let all = self.t.app.store.machines(self.pool.id).await.expect("machines");
        all.into_iter().find(|m| m.machine.name.as_str() == name).expect("machine")
    }

    /// Run an agent until the returned sender is dropped or fired.
    fn run(&self, state: State, host: agent::Host, addresses: Vec<IpAddr>) -> oneshot::Sender<()> {
        let (stop, stopped) = oneshot::channel::<()>();
        let addrs: Arc<agent::Addresses> = Arc::new(move || addresses.clone());
        tokio::spawn(async move {
            let _ = agent::run(&state, &host, BEAT, &*addrs, async {
                let _ = stopped.await;
            })
            .await;
        });
        stop
    }
}

/// Poll until `check` holds, or fail after 5 s.
async fn eventually<F: AsyncFn() -> bool>(what: &str, check: F) {
    for _ in 0..100 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

#[tokio::test]
async fn hub_then_spoke_join_and_come_online() {
    let s = Setup::new().await;
    let token = s.token(5).await;

    // Behind NAT with no hub yet: refused, and the token isn't spent.
    let (wg, _) = fake();
    let err = agent::join(&s.opts(&token, "pi", vec![]), &wg).await.expect_err("no hub");
    assert!(matches!(&err, agent::Error::Refused { code, .. } if code == "no_hub"), "{err}");
    let t =
        s.t.laravel
            .scope(async || s.t.app.store.find_join_token(&server::secrets::hash(&token)).await)
            .await
            .expect("db")
            .expect("token");
    assert_eq!(t.use_count, 0, "refused before spending");

    // A public machine joins and becomes the hub.
    let (hub_wg, hub_fake) = fake();
    let hub_state = agent::join(&s.opts(&token, "droplet", public()), &hub_wg).await.expect("hub joins");
    let first = hub_fake.applied().last().cloned().expect("config applied at join");
    assert!(first.forward && first.peers.is_empty());
    assert_eq!(first.address.to_string(), "10.80.0.1/24");
    let hub = s.machine("droplet").await;
    assert_eq!(
        s.t.laravel
            .scope(async || s.t.app.store.pool_by_id(s.pool.id).await)
            .await
            .expect("db")
            .expect("pool")
            .hub_machine_id,
        Some(hub.machine.id)
    );

    let _hub_running = s.run(hub_state, hub_wg, public());
    eventually("hub online", async || s.machine("droplet").await.machine.status == MachineStatus::Online).await;

    // A machine behind NAT joins: it peers with the hub, and the hub learns about it.
    let (pi_wg, pi_fake) = fake();
    let pi_state = agent::join(&s.opts(&token, "pi", vec![]), &pi_wg).await.expect("spoke joins");
    let cfg = pi_fake.applied().last().cloned().expect("config");
    assert!(!cfg.forward);
    assert_eq!(cfg.peers.len(), 1);
    assert_eq!(cfg.peers[0].endpoint, Some("127.0.0.1:51820".parse().expect("endpoint")));
    eventually("hub told about the pi", async || hub_fake.applied().last().is_some_and(|c| c.peers.len() == 1)).await;

    // Connected but no handshake yet: still joining. Then WireGuard shakes hands.
    let _pi_running = s.run(pi_state, pi_wg, vec![]);
    tokio::time::sleep(BEAT * 4).await;
    let pi = s.machine("pi").await;
    assert_eq!(pi.machine.status, MachineStatus::Joining);
    pi_fake.handshake(Timestamp::now().secs());
    eventually("pi online", async || s.machine("pi").await.machine.status == MachineStatus::Online).await;

    let attempt =
        s.t.laravel
            .scope(async || s.t.app.store.latest_attempt(pi.machine.id).await)
            .await
            .expect("db")
            .expect("attempt");
    assert_eq!(attempt.status(), JoinAttemptStatus::Succeeded);
    let pi = s.machine("pi").await;
    assert!(pi.presence.behind_nat && pi.presence.last_seen_at.is_some());
    let log = s.t.app.store.activity(s.pool.team_id, None, 50).await.expect("log");
    let joined = log.iter().filter(|e| matches!(e.activity, Activity::MachineJoined { .. })).count();
    assert_eq!(joined, 2, "hub and pi");
}

#[tokio::test]
async fn quiet_machines_go_offline_and_stuck_joins_fail() {
    let s = Setup::new().await;
    let token = s.token(5).await;
    let (hub_wg, _) = fake();
    let hub_state = agent::join(&s.opts(&token, "droplet", public()), &hub_wg).await.expect("hub");
    let stop = s.run(hub_state.clone(), hub_wg.clone(), public());
    eventually("hub online", async || s.machine("droplet").await.machine.status == MachineStatus::Online).await;

    let (pi_wg, _) = fake();
    agent::join(&s.opts(&token, "pi", vec![]), &pi_wg).await.expect("pi");

    // The hub's agent stops. Later, the watch notices both problems.
    drop(stop);
    // A ping it was sent never gets an answer.
    let (hub, pi) = (s.machine("droplet").await.machine, s.machine("pi").await.machine);
    let by = domain::ids::UserId(1);
    domain::store::PingStore::start_ping(&s.t.app.store, Some(hub.id), pi.id, by, 4, Timestamp::now())
        .await
        .expect("ping");
    // Right after a panel restart, silence is the panel's own downtime: nobody goes offline.
    // The panel was down for 200 s; 30 s after it started, the hub's last beat is 230 s old.
    let started = Timestamp::now().plus(Duration::from_secs(200));
    let soon = started.plus(Duration::from_secs(30));
    s.t.laravel.scope(async || server::agents::watch::tick(&s.t.app, soon, started).await).await.expect("tick");
    assert_eq!(s.machine("droplet").await.machine.status, MachineStatus::Online, "agents get time to reconnect");

    let later = started.plus(Duration::from_secs(300));
    s.t.laravel.scope(async || server::agents::watch::tick(&s.t.app, later, started).await).await.expect("tick");
    assert_eq!(s.machine("droplet").await.machine.status, MachineStatus::Offline);
    let pi = s.machine("pi").await;
    assert_eq!(pi.machine.status, MachineStatus::JoinFailed);
    let ping = domain::store::PingStore::latest_ping(&s.t.app.store, pi.machine.id).await.expect("db").expect("run");
    assert_eq!(ping.replies.map(|r| r.0), Some(vec![None; 4]), "unanswered: every packet lost");
    let attempt =
        s.t.laravel
            .scope(async || s.t.app.store.latest_attempt(pi.machine.id).await)
            .await
            .expect("db")
            .expect("attempt");
    assert_eq!(attempt.last_error.map(|e| e.0.kind.code()), Some(JoinErrorCode::HandshakeTimeout));

    let log = s.t.app.store.activity(s.pool.team_id, None, 50).await.expect("log");
    assert!(log.iter().any(|e| matches!(e.activity, Activity::MachineOffline { .. })));
    assert!(
        log.iter()
            .any(|e| matches!(e.activity, Activity::MachineJoinFailed { code: JoinErrorCode::HandshakeTimeout, .. }))
    );

    // It comes back: "back online" says since when.
    let _stop = s.run(hub_state, hub_wg, public());
    eventually("hub back", async || s.machine("droplet").await.machine.status == MachineStatus::Online).await;
    let log = s.t.app.store.activity(s.pool.team_id, None, 50).await.expect("log");
    assert!(log.iter().any(|e| matches!(e.activity, Activity::MachineOnline { offline_since: Some(_) })));
}

#[tokio::test]
async fn refusals_and_credentials() {
    let s = Setup::new().await;
    let single = s.token(1).await;
    let (wg, _) = fake();

    let bad = agent::join(&s.opts("join_nope", "x", public()), &wg).await.expect_err("bad token");
    assert!(matches!(&bad, agent::Error::Refused { code, .. } if code == "token_invalid"), "{bad}");
    let bad = agent::join(&s.opts(&single, "Not A Name", public()), &wg).await.expect_err("bad name");
    assert!(matches!(&bad, agent::Error::Refused { code, .. } if code == "bad_name"), "{bad}");

    agent::join(&s.opts(&single, "droplet", public()), &wg).await.expect("joins");
    let again = agent::join(&s.opts(&single, "other", public()), &wg).await.expect_err("used up");
    assert!(matches!(&again, agent::Error::Refused { code, .. } if code == "token_used_up"), "{again}");

    // Connecting needs the machine's credential.
    let url = agent::ws_url(&s.server, proto::CONNECT_PATH).expect("url");
    let mut req = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url).expect("req");
    req.headers_mut().insert("authorization", "Bearer intf_agent_wrong".parse().expect("header"));
    match tokio_tungstenite::connect_async(req).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => assert_eq!(res.status(), 401),
        other => panic!("expected 401, got {:?}", other.map(|_| ())),
    }
}

/// A hub and a spoke, both connected and online.
struct Mesh {
    s: Setup,
    hub: domain::machines::Machine,
    pi: domain::machines::Machine,
    hub_fake: Fake,
    pi_host: agent::Host,
    _stops: Vec<oneshot::Sender<()>>,
}

async fn mesh() -> Mesh {
    let s = Setup::new().await;
    let token = s.token(5).await;
    let (hub_host, hub_fake) = fake();
    let hub_state = agent::join(&s.opts(&token, "droplet", public()), &hub_host).await.expect("hub");
    hub_fake.handshake(Timestamp::now().secs());
    let (pi_host, pi_fake) = fake();
    let pi_state = agent::join(&s.opts(&token, "pi", vec![]), &pi_host).await.expect("pi");
    pi_fake.handshake(Timestamp::now().secs());
    let stops = vec![s.run(hub_state, hub_host, public()), s.run(pi_state, pi_host.clone(), vec![])];
    eventually("both online", async || {
        s.machine("droplet").await.machine.status == MachineStatus::Online
            && s.machine("pi").await.machine.status == MachineStatus::Online
    })
    .await;
    let hub = s.machine("droplet").await.machine;
    let pi = s.machine("pi").await.machine;
    Mesh { s, hub, pi, hub_fake, pi_host, _stops: stops }
}

impl Mesh {
    fn path(&self, m: &domain::machines::Machine) -> String {
        format!("/pools/{}/machines/{}", self.s.pool.uuid, m.uuid)
    }
}

#[tokio::test]
async fn machine_page_shows_metrics_links_and_peers() {
    let m = mesh().await;
    eventually("metrics and a link", async || {
        let page = m.s.t.visit(&m.path(&m.pi)).await.json();
        page["props"]["resources"]["cpu"]["pct"] == 12.5
            && !m.s.t.app.store.links(m.s.pool.id).await.expect("links").is_empty()
    })
    .await;
    let page = m.s.t.visit(&m.path(&m.pi)).await.json();
    assert_eq!(page["component"], "machines/show");
    let props = &page["props"];
    assert_eq!(props["machine"]["hostname"], "pi.home.intf");
    assert_eq!(props["machine"]["is_hub"], false);
    assert_eq!(props["machine"]["can_be_hub"], false);
    assert!(props["machine"]["uptime_seconds"].as_u64().is_some(), "uptime from the reported boot time");
    assert_eq!(props["resources"]["memory"]["swap_used_bytes"], 0);
    // 512 MiB of 4 GiB, as a percent for the 0..100 chart.
    assert_eq!(props["resources"]["memory"]["series"][0], 12.5);
    assert_eq!(props["history"]["range"], "24h");
    // An hour of raw samples, and the network the fake agent reports (1 KB in per sample).
    let hour = m.s.t.visit(&format!("{}?range=1h", m.path(&m.pi))).await.json();
    assert_eq!(hour["props"]["history"]["points"][0]["cpu"], 12.5);
    // After a watch pass the minute rollups feed the 24-hour chart.
    let now = Timestamp::now();
    m.s.t.laravel.scope(async || server::agents::watch::tick(&m.s.t.app, now, now).await).await.expect("tick");
    let day = m.s.t.visit(&m.path(&m.pi)).await.json();
    assert_eq!(day["props"]["history"]["points"][0]["cpu"], 12.5);
    assert_eq!(props["peers"][0]["name"], "droplet");
    assert_eq!(props["peers"][0]["relation"], "connects_out");
    assert_eq!(props["ping_sources"][0]["label"], "droplet (hub)");
    assert_eq!(m.s.t.visit(&format!("{}/edit", m.path(&m.pi))).await.json()["props"]["open"], "edit");

    // Another pool's machine path is 404.
    let other = m.s.t.create_pool(json!({ "name": "other" })).await;
    let res = m.s.t.visit(&format!("/pools/{other}/machines/{}", m.pi.uuid)).await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ping_from_the_hub() {
    let m = mesh().await;
    let res = m.s.t.post(&format!("{}/pings", m.path(&m.pi)), json!({ "from": m.hub.uuid.to_string() })).await;
    assert!(res.status.is_redirection(), "{}", res.text());
    eventually("ping done", async || {
        let page = m.s.t.visit(&m.path(&m.pi)).await.json();
        page["props"]["ping"]["running"] == false
    })
    .await;
    let ping = m.s.t.visit(&m.path(&m.pi)).await.json()["props"]["ping"].clone();
    assert_eq!(ping["from"], m.hub.uuid.to_string(), "the select's value, so the dropdown keeps it selected");
    assert_eq!(ping["replies"].as_array().map(Vec::len), Some(4));
    eventually("the ping measured the link", async || {
        m.s.t.app.store.links(m.s.pool.id).await.expect("links").first().is_some_and(|l| l.latency_ms.is_some())
    })
    .await;

    let res = m.s.t.post_json(&format!("{}/pings", m.path(&m.pi)), json!({ "from": m.pi.uuid.to_string() })).await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY, "not from itself");
}

#[tokio::test]
async fn edit_and_remove_a_machine() {
    let m = mesh().await;
    let path = m.path(&m.pi);
    let res = m.s.t.request_json("PATCH", &path, json!({ "name": "pi", "labels": [], "is_hub": true })).await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY, "behind NAT can't be hub");
    let res = m.s.t.request("PATCH", &path, Some(json!({ "name": "pi-4", "labels": ["home"], "note": "attic" }))).await;
    assert!(res.status.is_redirection(), "{}", res.text());
    let page = m.s.t.visit(&path).await.json();
    assert_eq!(
        (page["props"]["machine"]["name"].as_str(), page["props"]["machine"]["labels"][0].as_str()),
        (Some("pi-4"), Some("home"))
    );

    let res = m.s.t.request("DELETE", &path, None).await;
    assert!(res.status.is_redirection());
    assert_eq!(m.s.t.visit(&path).await.status, laravel::axum::http::StatusCode::NOT_FOUND);
    eventually("hub forgets the pi", async || m.hub_fake.applied().last().is_some_and(|c| c.peers.is_empty())).await;
    let log = m.s.t.app.store.activity(m.s.pool.team_id, None, 50).await.expect("log");
    assert!(log.iter().any(|e| e.activity == Activity::MachineRemoved));
}

#[tokio::test]
async fn terminal_end_to_end() {
    let m = mesh().await;
    let t = &m.s.t;
    let open = format!("{}/terminal", m.path(&m.hub));

    // Sudo mode first.
    assert_ne!(t.visit(&open).await.location().map(str::to_owned), None);
    assert!(!t.visit(&open).await.location().unwrap_or_default().contains("/terminal/"), "not without confirming");
    t.post("/account/confirm-password", json!({ "password": common::PASSWORD })).await;
    let res = t.request_json("GET", &format!("{open}?user=root"), json!({})).await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY, "root isn't on the allowlist");
    let to = t.visit(&open).await.location().expect("session").to_owned();
    assert!(to.starts_with(&format!("{open}/")), "{to}");

    let page = t.visit(&to).await.json();
    assert_eq!(page["props"]["current"]["unix_user"], "sam");
    let ws_url = page["props"]["current"]["ws_url"].as_str().expect("ws url").to_owned();
    assert!(ws_url.starts_with("ws://localhost:3000/pools/"), "{ws_url}");

    // The browser's socket: same server, real address; Origin must be the panel.
    let local = ws_url.replace("ws://localhost:3000", &m.s.server.replace("http://", "ws://"));
    let request = |origin: &str| {
        let mut req = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(local.as_str())
            .expect("req");
        req.headers_mut().insert("cookie", t.cookie_header().parse().expect("cookie"));
        req.headers_mut().insert("origin", origin.parse().expect("origin"));
        req
    };
    match tokio_tungstenite::connect_async(request("http://evil.example")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => assert_eq!(res.status(), 403),
        other => panic!("expected 403, got {:?}", other.map(|_| ())),
    }
    let (mut ws, _) = tokio_tungstenite::connect_async(request("http://localhost:3000")).await.expect("socket");
    use futures_util::{SinkExt, StreamExt};
    let mut seen = Vec::new();
    ws.send(tokio_tungstenite::tungstenite::Message::text(r#"{"type":"input","data":"hello"}"#)).await.expect("send");
    while !String::from_utf8_lossy(&seen).contains("hello") {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("output in time") {
            Some(Ok(msg)) => seen.extend_from_slice(&msg.into_data()),
            other => panic!("socket ended: {other:?}"),
        }
    }
    assert!(String::from_utf8_lossy(&seen).starts_with("fake shell"));

    // Closing ends the session.
    let res = t.request("DELETE", &to, None).await;
    assert!(res.status.is_redirection());
    let uuid: domain::ids::TerminalSessionUuid = to.rsplit('/').next().expect("uuid").parse().expect("uuid");
    let s = domain::store::TerminalStore::terminal(&t.app.store, uuid).await.expect("db").expect("session");
    assert!(s.ended_at.is_some());
    // The browser's socket ends too, after the close: still one "closed" in the log.
    drop(ws);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let log = t.app.store.activity(m.s.pool.team_id, None, 50).await.expect("log");
    let closed = log.iter().filter(|e| matches!(e.activity, Activity::TerminalClosed { .. })).count();
    assert_eq!(closed, 1, "one close, one event");
}

#[tokio::test]
async fn pool_overview_network_and_activity() {
    let m = mesh().await;
    let base = format!("/pools/{}", m.s.pool.uuid);
    eventually("a link and metrics", async || {
        let page = m.s.t.visit(&base).await.json();
        page["props"]["links"].as_array().is_some_and(|l| !l.is_empty())
            && page["props"]["machines"][0]["usage"]["cpu_pct"] == 12.5
    })
    .await;
    let page = m.s.t.visit(&base).await.json();
    let props = &page["props"];
    assert_eq!(props["machines"].as_array().map(Vec::len), Some(2));
    assert_eq!(props["links"][0]["to"], "droplet");
    assert_eq!(props["links"][0]["to_hub"], true);
    assert!(props["cpu"]["cores"].as_i64().is_some_and(|c| c > 0));
    assert_eq!(props["mesh"]["total"], 1);
    assert!(props["offline"].as_array().is_some_and(Vec::is_empty));

    let net = m.s.t.visit(&format!("{base}/network")).await.json();
    assert_eq!(net["component"], "pools/network");
    assert_eq!(net["props"]["nodes"].as_array().map(Vec::len), Some(2));
    assert_eq!(net["props"]["links"][0]["endpoints"][0], "127.0.0.1:51820");

    let feed = m.s.t.visit(&format!("{base}/activity")).await.json();
    let kinds: Vec<&str> =
        feed["props"]["events"].as_array().expect("events").iter().filter_map(|e| e["kind"].as_str()).collect();
    assert!(kinds.contains(&"machine_joined") && kinds.contains(&"join_token_created"), "{kinds:?}");
    let machines_only = m.s.t.visit(&format!("{base}/activity?filter=machines")).await.json();
    assert!(
        machines_only["props"]["events"].as_array().expect("events").iter().all(|e| e["kind"] != "join_token_created")
    );
}

#[tokio::test]
async fn add_machine_page_runs_a_join_live() {
    let s = Setup::new().await;
    let create = format!("/pools/{}/machines/create", s.pool.uuid);
    let page = s.t.visit(&create).await.json();
    assert_eq!(page["component"], "machines/create");
    let token = page["props"]["token"]["value"].as_str().expect("token").to_owned();
    assert!(page["props"]["attempt"].is_null());
    assert_eq!(page["props"]["install_url"], "http://localhost:3000/install.sh");
    let again = s.t.visit(&create).await.json();
    assert_eq!(again["props"]["token"]["value"], token.as_str(), "same command on reload");

    // The page's choices reach the token.
    let res =
        s.t.request(
            "PATCH",
            &format!("/pools/{}/join-tokens/current", s.pool.uuid),
            Some(json!({ "kind": "linux", "name": "droplet", "labels": ["cloud"] })),
        )
        .await;
    assert!(res.status.is_redirection(), "{}", res.text());

    let (host, _) = fake();
    let state = agent::join(&s.opts(&token, "droplet", public()), &host).await.expect("joins with the page's token");
    let _run = s.run(state, host, public());
    eventually("the page sees it join", async || {
        let p = s.t.visit_partial(&create, "machines/create", "attempt").await.json();
        p["props"]["attempt"]["steps"].as_array().is_some_and(|st| st.iter().all(|x| x["status"] == "done"))
    })
    .await;
    // The page moves on to the result; after that, Add machine starts over.
    let a =
        s.t.laravel
            .scope(async || s.t.app.store.latest_attempt(s.machine("droplet").await.machine.id).await)
            .await
            .expect("db")
            .expect("attempt");
    let joined = s.t.visit(&format!("/pools/{}/join-attempts/{}", s.pool.uuid, a.uuid)).await.json();
    assert_eq!(joined["component"], "machines/joined");
    assert_eq!(joined["props"]["attempt"]["machine_name"], "droplet");
    let next = s.t.visit(&create).await.json();
    assert_eq!(next["component"], "machines/create", "not the old result again");
    assert_ne!(next["props"]["token"]["value"], token.as_str(), "a new command for the next machine");
    assert!(next["props"]["attempt"].is_null());
    assert_ne!(next["props"]["name"], "droplet", "the form starts empty");
    assert_eq!(next["props"]["labels"], json!([]));
    let labels: Vec<String> = store::run!(&s.t.app.pool, |p| {
        sqlx::query_scalar(
            "SELECT l.label FROM machine_labels l JOIN machines m ON m.id = l.machine_id WHERE m.name = 'droplet'",
        )
        .fetch_all(p)
        .await
    })
    .expect("labels");
    assert_eq!(labels, ["cloud"]);

    let script = s.t.get("/install.sh").await.text();
    assert!(script.starts_with("#!/bin/sh") && script.contains("SERVER=\"http://localhost:3000\""));
    // macOS's sh (bash 3.2) under sudo reads a non-ASCII byte after `$NAME` as part of the name.
    assert!(script.is_ascii(), "install.sh must be plain ASCII");
}

#[tokio::test]
async fn draining_turns_ready_off_and_sends_agents_away() {
    let s = Setup::new().await;
    let token = s.token(5).await;
    let (hub_wg, _) = fake();
    let state = agent::join(&s.opts(&token, "droplet", public()), &hub_wg).await.expect("hub");
    let _run = s.run(state, hub_wg, public());
    eventually("hub online", async || s.machine("droplet").await.machine.status == MachineStatus::Online).await;
    assert_eq!(s.t.get("/health/ready").await.status, laravel::axum::http::StatusCode::OK);

    s.t.app.drain();
    assert_eq!(s.t.get("/health/ready").await.status, laravel::axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(s.t.get("/health/live").await.status, laravel::axum::http::StatusCode::OK, "still alive");
    eventually("the agent was closed for the restart", async || {
        store::run!(&s.t.app.pool, |p| {
            sqlx::query_scalar::<_, String>(
                "SELECT disconnect_reason FROM agent_connections WHERE disconnect_reason IS NOT NULL",
            )
            .fetch_all(p)
            .await
        })
        .expect("rows")
        .iter()
        .any(|r| r == "server_restart")
    })
    .await;
}

#[tokio::test]
async fn access_rules_reach_the_agents_firewalls_and_fail_closed() {
    use domain::{
        access::{AccessMode, Protocol, RuleSpec, Selector},
        store::AccessStore,
    };
    let s = Setup::new().await;
    let token = s.token(5).await;
    let (hub_host, hub_wg) = fake();
    let hub_state = agent::join(&s.opts(&token, "droplet", public()), &hub_host).await.expect("hub");
    hub_wg.handshake(Timestamp::now().secs());
    let (pi_host, pi_wg) = fake();
    let pi_state = agent::join(&s.opts(&token, "pi", vec![]), &pi_host).await.expect("pi");
    pi_wg.handshake(Timestamp::now().secs());
    let _stops = [s.run(hub_state, hub_host.clone(), public()), s.run(pi_state, pi_host.clone(), vec![])];
    let (hub, pi) = (s.machine("droplet").await.machine, s.machine("pi").await.machine);
    let pi_fw = pi_host.firewall.fake().expect("fake firewall");
    let hub_fw = hub_host.firewall.fake().expect("fake firewall");
    eventually("allow-all: no rules", async || {
        s.t.app.store.firewall_states(s.pool.id).await.expect("states").len() == 2
    })
    .await;
    assert!(pi_fw.lock().expect("lock").rules.is_none());

    // Default-deny with one rule: the hub may ssh to the pi, nothing else.
    s.t.app.store.set_access_mode(s.pool.id, AccessMode::DefaultDeny).await.expect("mode");
    let spec = RuleSpec {
        name: "ssh".into(),
        from: Selector::Machine(hub.id),
        to: Selector::Machine(pi.id),
        protocol: Protocol::Tcp,
        ports: vec!["22".parse().expect("port")],
        enabled: true,
    };
    let by = domain::ids::UserId(1);
    s.t.app.store.create_access_rule(s.pool.id, spec.clone(), by, Timestamp::now()).await.expect("rule");
    s.t.laravel.scope(async || server::agents::push_pool(&s.t.app, s.pool.id).await).await;
    eventually("rules applied", async || pi_fw.lock().expect("lock").rules.is_some()).await;
    let rules = pi_fw.lock().expect("lock").rules.clone().expect("rules");
    assert_eq!(rules.allow.len(), 1);
    assert_eq!((rules.allow[0].from, rules.allow[0].ports.clone()), (hub.mesh_ip.0, vec![(22, 22)]));
    eventually("hub denies everything", async || {
        hub_fw.lock().expect("lock").rules.as_ref().is_some_and(|r| r.allow.is_empty())
    })
    .await;
    eventually("the pi reports the version", async || {
        let states = s.t.app.store.firewall_states(s.pool.id).await.expect("states");
        states
            .iter()
            .any(|f| f.machine_id == pi.id && f.rules_version == i64::try_from(rules.version).expect("63 bits"))
    })
    .await;

    // A label edit changes which rules apply: the pi gets them without anyone touching rules.
    let web = RuleSpec {
        name: "web".into(),
        to: Selector::Label("web".parse().expect("label")),
        ports: vec!["80".parse().expect("port")],
        ..spec.clone()
    };
    s.t.app.store.create_access_rule(s.pool.id, web, by, Timestamp::now()).await.expect("rule");
    let path = format!("/pools/{}/machines/{}", s.pool.uuid, pi.uuid);
    assert!(
        s.t.request("PATCH", &path, Some(json!({ "name": "pi", "labels": ["web"] }))).await.status.is_redirection()
    );
    eventually("label rule applied", async || {
        pi_fw.lock().expect("lock").rules.as_ref().is_some_and(|r| r.allow.iter().any(|a| a.ports == [(80, 80)]))
    })
    .await;

    // The pi can't apply the next rules: it takes its mesh down and says why.
    pi_fw.lock().expect("lock").fail_with = Some("nft: command not found".into());
    s.t.app
        .store
        .create_access_rule(
            s.pool.id,
            RuleSpec { name: "ping".into(), protocol: Protocol::Icmp, ..spec },
            by,
            Timestamp::now(),
        )
        .await
        .expect("rule");
    s.t.laravel.scope(async || server::agents::push_pool(&s.t.app, s.pool.id).await).await;
    eventually("failed closed", async || {
        let states = s.t.app.store.firewall_states(s.pool.id).await.expect("states");
        !pi_wg.is_up()
            && states.iter().any(|f| f.machine_id == pi.id && f.error.as_deref() == Some("nft: command not found"))
    })
    .await;
}

#[tokio::test]
async fn logs_ship_from_the_agent_and_can_be_searched() {
    let m = mesh().await;
    let path = m.path(&m.pi);
    let add = format!("{path}/log-sources");
    let bad = m.s.t.post_json(&add, json!({ "kind": "journald_unit", "target": "--since=yesterday" })).await;
    assert_eq!(bad.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    let bad = m.s.t.post_json(&add, json!({ "kind": "file", "target": "/var/log/../../etc/shadow" })).await;
    assert_eq!(bad.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        m.s.t.post(&add, json!({ "kind": "journald_unit", "target": "nginx.service" })).await.status.is_redirection()
    );

    // The fake agent writes a line every 100 ms; they arrive in a batch a second.
    eventually("lines arrive", async || {
        let page = m.s.t.visit(&path).await.json();
        page["props"]["logs"]["lines"].as_array().is_some_and(|l| l.len() >= 5)
    })
    .await;
    let page = m.s.t.visit(&path).await.json();
    let logs = &page["props"]["logs"];
    assert_eq!(logs["sources"][0]["target"], "nginx.service");
    assert_eq!(logs["lines"][0]["source"], "nginx.service");
    assert!(logs["lines"][0]["message"].as_str().is_some_and(|t| t.starts_with("nginx.service: fake line")));

    let warnings = m.s.t.visit(&format!("{path}?log_level=warning")).await.json();
    let levels: Vec<&str> = warnings["props"]["logs"]["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter_map(|l| l["level"].as_str())
        .collect();
    assert!(!levels.is_empty() && levels.iter().all(|l| *l == "warning"), "{levels:?}");
    let found = m.s.t.visit(&format!("{path}?log_q=line+3")).await.json();
    assert!(
        found["props"]["logs"]["lines"]
            .as_array()
            .expect("lines")
            .iter()
            .all(|l| { l["message"].as_str().is_some_and(|t| t.contains("line") && t.contains('3')) })
    );

    let uuid = logs["sources"][0]["uuid"].as_str().expect("uuid").to_owned();
    assert!(m.s.t.request("DELETE", &format!("{add}/{uuid}"), None).await.status.is_redirection());
    let page = m.s.t.visit(&path).await.json();
    assert!(page["props"]["logs"]["sources"].as_array().expect("sources").is_empty());
    assert!(page["props"]["logs"]["lines"].as_array().expect("lines").is_empty(), "its lines went with it");
}

#[tokio::test]
async fn a_chatty_machine_is_held_to_its_log_budget() {
    let t = TestApp::with(|c| c.agents.log_lines_per_minute = 3).await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let server = t.listen().await;
    let pool = t
        .laravel
        .scope(async || t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await)
        .await
        .expect("db")
        .expect("pool");
    let s = Setup { t, server, pool };
    let token = s.token(5).await;
    let (hub_host, hub_wg) = fake();
    let hub = agent::join(&s.opts(&token, "droplet", public()), &hub_host).await.expect("hub");
    hub_wg.handshake(Timestamp::now().secs());
    let _stop = s.run(hub, hub_host, public());
    let machine = s.machine("droplet").await.machine;
    let path = format!("/pools/{}/machines/{}", s.pool.uuid, machine.uuid);
    s.t.post(&format!("{path}/log-sources"), json!({ "kind": "file", "target": "/var/log/app.log" })).await;
    eventually("lines dropped and counted", async || {
        let logs = s.t.visit(&path).await.json()["props"]["logs"].clone();
        logs["sources"][0]["dropped"].as_i64().is_some_and(|d| d > 0)
    })
    .await;
    let lines = s.t.visit(&path).await.json()["props"]["logs"]["lines"].as_array().map(Vec::len);
    assert_eq!(lines, Some(3), "only the budget is kept");
}

#[tokio::test]
async fn maintenance_silences_alerts_and_actions_need_the_name() {
    use domain::{
        machines::PresenceUpdate,
        store::{AgentConnectionStore, MaintenanceStore, NotificationStore},
    };
    let m = mesh().await;
    let path = m.path(&m.pi);
    let hub_path = m.path(&m.hub);
    let res = m.s.t.post_json(&format!("{hub_path}/maintenance"), json!({ "isolate": true })).await;
    assert_eq!(res.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY, "the hub can't be isolated");
    assert!(
        m.s.t
            .post(&format!("{path}/maintenance"), json!({ "minutes": 60, "note": "disk swap" }))
            .await
            .status
            .is_redirection()
    );
    let page = m.s.t.visit(&path).await.json();
    assert_eq!(page["props"]["machine"]["maintenance"]["note"], "disk swap");
    assert!(
        m.s.t.visit(&format!("/pools/{}", m.s.pool.uuid)).await.json()["props"]["machines"]
            .as_array()
            .expect("rows")
            .iter()
            .any(|r| r["maintenance"].is_object()),
        "the badge on the overview"
    );

    // Powered off during maintenance: nothing is sent, nothing rings.
    let long_ago = Timestamp(Timestamp::now().0 - 600);
    let update = PresenceUpdate { wg_endpoint: None, public_ip: None, behind_nat: true, last_handshake_at: None };
    drop(m._stops);
    // The server records the disconnect only after handling the agent's last message, so no
    // late heartbeat can bring pi back online after the presence below.
    eventually("pi disconnected", async || !m.s.t.app.store.is_connected(m.pi.id).await.expect("connected")).await;
    m.s.t.app.store.record_presence(m.pi.id, update, long_ago).await.expect("presence");
    m.s.t.app.store.mark_stale_offline(Timestamp(Timestamp::now().0 - 60)).await.expect("offline");
    m.s.t
        .laravel
        .scope(async || server::alerts::evaluate::tick(&m.s.t.app, Timestamp::now()).await)
        .await
        .expect("tick");
    assert!(m.s.t.app.store.notifications(domain::ids::UserId(1), None, 10).await.expect("bell").is_empty());
    // Over: the alert fires.
    m.s.t.app.store.set_maintenance(m.pi.id, None, Timestamp::now()).await.expect("end");
    m.s.t
        .laravel
        .scope(async || server::alerts::evaluate::tick(&m.s.t.app, Timestamp::now()).await)
        .await
        .expect("tick");
    assert_eq!(
        m.s.t.app.store.notifications(domain::ids::UserId(1), None, 10).await.expect("bell")[0].title,
        "pi went offline"
    );
}

#[tokio::test]
async fn restart_and_reboot_need_sudo_and_the_name_typed_back() {
    let m = mesh().await;
    let path = m.path(&m.pi);
    m.s.t.post("/account/confirm-password", json!({ "password": common::PASSWORD })).await;
    let wrong = m.s.t.post_json(&format!("{path}/restart-agent"), json!({ "confirm": "droplet" })).await;
    assert_eq!(wrong.status, laravel::axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    assert!(m.s.t.post(&format!("{path}/restart-agent"), json!({ "confirm": "pi" })).await.status.is_redirection());
    assert!(m.s.t.post(&format!("{path}/reboot"), json!({ "confirm": "pi" })).await.status.is_redirection());
    eventually("the agent was asked", async || m.pi_host.fake_actions.lock().expect("lock").len() == 2).await;
    assert_eq!(*m.pi_host.fake_actions.lock().expect("lock"), ["restart_agent", "reboot"]);
}
