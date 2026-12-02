//! Pools: create, show, settings, hub, delete, and who may do what.

mod common;

use common::{PASSWORD, TestApp};
use domain::{
    activity::Activity,
    ids::{PoolUuid, TeamId},
    machines::{MachineKind, NewMachine, PresenceUpdate},
    store::{ActivityStore, MachineStore, PoolStore},
    time::Timestamp,
};
use route::http::StatusCode;
use serde_json::json;

async fn pool_id(t: &TestApp, uuid: &str) -> domain::pools::Pool {
    t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await.expect("db").expect("pool")
}

async fn add_machine(
    t: &TestApp,
    pool: &domain::pools::Pool,
    name: &str,
    n: u8,
    public: Option<&str>,
) -> domain::machines::Machine {
    let key = format!("{n:0>42}A=").parse().expect("key");
    let new = NewMachine {
        pool_id: pool.id,
        name: name.parse().expect("name"),
        kind: MachineKind::Linux,
        wg_public_key: key,
        created_by: None,
        labels: vec![],
    };
    let m = t.app.store.add_machine(new, Timestamp::now()).await.expect("machine");
    if let Some(ip) = public {
        let update = PresenceUpdate {
            wg_endpoint: None,
            public_ip: Some(ip.parse().expect("ip")),
            behind_nat: false,
            last_handshake_at: None,
        };
        t.app.store.record_presence(m.id, update, Timestamp::now()).await.expect("presence");
    }
    m
}

#[tokio::test]
async fn first_pool_from_home() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    assert_eq!(t.visit("/").await.location(), Some("/pools/create"));
    let page = t.visit("/pools/create").await.json();
    assert_eq!(page["props"]["default_cidr"], "10.80.0.0/24");

    let uuid = t.create_pool(json!({ "name": "Sam's Home" })).await;
    assert_eq!(t.visit("/").await.location().map(str::to_owned), Some(format!("/pools/{uuid}")));
    let page = t.visit(&format!("/pools/{uuid}")).await.json();
    assert_eq!(page["component"], "pools/show");
    assert_eq!(page["props"]["pool"]["slug"], "sams-home");
    assert_eq!(page["props"]["pool"]["mesh_cidr"], "10.80.0.0/24");
    assert_eq!(page["props"]["next_ips"], json!(["10.80.0.1", "10.80.0.2", "10.80.0.3"]));

    let again = t.create_pool(json!({ "name": "Sam's home" })).await;
    let page = t.visit(&format!("/pools/{again}")).await.json();
    assert_eq!(page["props"]["pool"]["slug"], "sams-home-2", "same name, next slug");
    assert_eq!(page["props"]["pool"]["mesh_cidr"], "10.80.1.0/24");
}

#[tokio::test]
async fn a_picked_network_is_checked() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    for (cidr, why) in [("8.8.8.0/24", "private"), ("10.80.0.7/24", "network"), ("10.0.0.0/8", "/16")] {
        let res = t.post_json("/pools", json!({ "name": "x", "mesh_cidr": cidr })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{cidr}");
        assert!(
            res.json()["errors"]["mesh_cidr"].to_string().contains(why) || why == "network",
            "{cidr}: {}",
            res.text()
        );
    }
    t.create_pool(json!({ "name": "a", "mesh_cidr": "192.168.50.0/24" })).await;
    let res = t.post_json("/pools", json!({ "name": "b", "mesh_cidr": "192.168.50.0/25" })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "overlap");
}

#[tokio::test]
async fn settings_and_hub() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = pool_id(&t, &uuid).await;
    let pi = add_machine(&t, &pool, "pi", 1, None).await;
    let droplet = add_machine(&t, &pool, "droplet", 2, Some("203.0.113.10")).await;

    let page = t.visit(&format!("/pools/{uuid}/settings")).await.json();
    assert_eq!(page["props"]["pool"]["listen_port"], 51820);
    assert_eq!(page["props"]["machines"].as_array().map(Vec::len), Some(2));
    assert!(page["props"]["open"].is_null());
    assert_eq!(t.visit(&format!("/pools/{uuid}/settings/rotate-keys")).await.json()["props"]["open"], "rotate");

    let form = |hub: Option<String>, port: &str| json!({ "name": "Home lab", "description": "basement", "listen_port": port, "keepalive_s": "20", "hub_uuid": hub });
    let path = format!("/pools/{uuid}/settings");
    let res = t.request_json("PATCH", &path, form(None, "70000")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "port");
    let res = t.request_json("PATCH", &path, form(Some(pi.uuid.to_string()), "51821")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "behind NAT can't be hub");
    let res = t.request("PATCH", &path, Some(form(Some(droplet.uuid.to_string()), "51821"))).await;
    assert!(res.status.is_redirection(), "{}", res.text());

    let page = t.visit(&path).await.json();
    assert_eq!(page["props"]["pool"]["name"], "Home lab");
    assert_eq!(page["props"]["pool"]["listen_port"], 51821);
    assert_eq!(page["props"]["pool"]["keepalive_s"], 20);
    assert_eq!(page["props"]["pool"]["hub_uuid"], droplet.uuid.to_string());
    let show = t.visit(&format!("/pools/{uuid}")).await.json();
    assert_eq!(show["props"]["pool"]["hub_name"], "droplet");

    let log = t.app.store.activity(pool.team_id, None, 20).await.expect("log");
    let kinds: Vec<_> = log.iter().map(|e| &e.activity).collect();
    assert!(kinds.iter().any(|a| matches!(a, Activity::HubChanged { to, .. } if *to == droplet.uuid)));
    assert!(kinds.iter().any(|a| matches!(a, Activity::PoolRenamed { to, .. } if to == "Home lab")));
}

#[tokio::test]
async fn delete_only_when_empty() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = pool_id(&t, &uuid).await;
    let m = add_machine(&t, &pool, "pi", 1, None).await;

    let res = t.request_json("DELETE", &format!("/pools/{uuid}"), json!({})).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    t.app.store.remove_machine(m.id, Timestamp::now()).await.expect("remove");
    let res = t.request("DELETE", &format!("/pools/{uuid}"), None).await;
    assert!(res.status.is_redirection());
    assert_eq!(t.visit(&format!("/pools/{uuid}")).await.status, StatusCode::NOT_FOUND);
    assert!(
        t.app
            .store
            .activity(TeamId(pool.team_id.0), None, 5)
            .await
            .expect("log")
            .iter()
            .any(|e| e.activity == Activity::PoolDeleted)
    );
}

#[tokio::test]
async fn outsiders_get_404_and_members_cannot_manage() {
    let t = TestApp::with(|c| c.accounts.registration_open = true).await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = pool_id(&t, &uuid).await;
    let owner = t.visit(&format!("/pools/{uuid}")).await.json();
    assert_eq!(owner["props"]["team"]["can_open_terminals"], true);

    t.new_browser();
    t.post("/register", json!({ "name": "Eve", "email": "eve@example.com", "password": PASSWORD, "terms": true }))
        .await;
    assert_eq!(t.visit(&format!("/pools/{uuid}")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.request("DELETE", &format!("/pools/{uuid}"), None).await.status, StatusCode::NOT_FOUND);

    // Make Eve a plain member: she can look, not change.
    let eve: i64 = store::run!(&t.app.pool, |p| {
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'eve@example.com'").fetch_one(p).await
    })
    .expect("eve");
    let team = server::access::teams(&t.app.pool);
    let row = teams::Store::team(team.store(), pool.team_id.0).await.expect("db").expect("team");
    team.add_member(&row, eve, server::access::TeamRole::Member).await.expect("member");
    assert_eq!(t.visit(&format!("/pools/{uuid}")).await.status, StatusCode::OK);
    assert_eq!(t.request("DELETE", &format!("/pools/{uuid}"), None).await.status, StatusCode::FORBIDDEN);
    let res = t
        .request(
            "POST",
            &format!("/pools/{uuid}/tokens"),
            Some(json!({ "name": "x", "max_uses": "1", "expires_in_s": 900 })),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // No shell for members, even after confirming the password.
    let m = add_machine(&t, &pool, "pi", 1, None).await;
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    let open = format!("/pools/{uuid}/machines/{}/terminal", m.uuid.0);
    assert_eq!(t.visit(&open).await.status, StatusCode::FORBIDDEN);
    // …and no Terminal button to find out.
    let page = t.visit(&format!("/pools/{uuid}/machines/{}", m.uuid.0)).await.json();
    assert_ne!(page["props"]["team"]["can_open_terminals"], true);
}

#[tokio::test]
async fn a_missing_pool_renders_the_error_page_as_a_404() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let res = t.visit("/pools/01a22b8d-6d12-7243-9dc0-ff849751188e").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let page = res.json();
    assert_eq!(page["component"], "errors/show");
    assert_eq!(page["props"]["status"], 404);
    assert!(page["props"]["request_id"].is_null());
}

#[tokio::test]
async fn the_feed_shows_the_teams_sign_ins_and_sign_outs() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    t.post("/logout", json!({})).await;
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;

    let feed = t.visit(&format!("/pools/{uuid}/activity?filter=security")).await.json();
    let texts: Vec<&str> =
        feed["props"]["events"].as_array().expect("events").iter().filter_map(|e| e["data"]["text"].as_str()).collect();
    assert!(texts.contains(&"signed out of the panel") && texts.contains(&"signed in to the panel"), "{texts:?}");
}

#[tokio::test]
async fn updates_page_lists_each_machine() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = pool_id(&t, &uuid).await;
    add_machine(&t, &pool, "pi", 1, None).await;

    let res = t.visit(&format!("/pools/{uuid}/updates")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let page = res.json();
    assert_eq!(page["component"], "pools/updates");
    assert_eq!(page["props"]["machines"][0]["name"], "pi", "{page}");
}
