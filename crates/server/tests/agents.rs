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
    store::{ActivityStore, JoinAttemptStore, JoinTokenStore, MachineStore, PoolStore},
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
        let pool = t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await.expect("db").expect("pool");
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
    let t = s.t.app.store.find_join_token(&server::secrets::hash(&token)).await.expect("db").expect("token");
    assert_eq!(t.use_count, 0, "refused before spending");

    // A public machine joins and becomes the hub.
    let (hub_wg, hub_fake) = fake();
    let hub_state = agent::join(&s.opts(&token, "droplet", public()), &hub_wg).await.expect("hub joins");
    let first = hub_fake.applied().last().cloned().expect("config applied at join");
    assert!(first.forward && first.peers.is_empty());
    assert_eq!(first.address.to_string(), "10.80.0.1/24");
    let hub = s.machine("droplet").await;
    assert_eq!(
        s.t.app.store.pool_by_id(s.pool.id).await.expect("db").expect("pool").hub_machine_id,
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

    let attempt = s.t.app.store.latest_attempt(pi.machine.id).await.expect("db").expect("attempt");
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
    let stop = s.run(hub_state, hub_wg, public());
    eventually("hub online", async || s.machine("droplet").await.machine.status == MachineStatus::Online).await;

    let (pi_wg, _) = fake();
    agent::join(&s.opts(&token, "pi", vec![]), &pi_wg).await.expect("pi");

    // The hub's agent stops. Later, the watch notices both problems.
    drop(stop);
    let later = Timestamp::now().plus(Duration::from_secs(300));
    server::agents::watch::tick(&s.t.app, later).await.expect("tick");
    assert_eq!(s.machine("droplet").await.machine.status, MachineStatus::Offline);
    let pi = s.machine("pi").await;
    assert_eq!(pi.machine.status, MachineStatus::JoinFailed);
    let attempt = s.t.app.store.latest_attempt(pi.machine.id).await.expect("db").expect("attempt");
    assert_eq!(attempt.last_error.map(|e| e.0.kind.code()), Some(JoinErrorCode::HandshakeTimeout));

    let log = s.t.app.store.activity(s.pool.team_id, None, 50).await.expect("log");
    assert!(log.iter().any(|e| matches!(e.activity, Activity::MachineOffline { .. })));
    assert!(
        log.iter()
            .any(|e| matches!(e.activity, Activity::MachineJoinFailed { code: JoinErrorCode::HandshakeTimeout, .. }))
    );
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
