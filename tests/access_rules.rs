//! Access rules over HTTP: the Rules page, rule edits, the checker and the default-deny
//! switch (sudo mode), and that every change is logged.

mod common;

use common::{PASSWORD, TestApp};
use domain::{
    access::AccessMode,
    activity::Activity,
    ids::PoolUuid,
    machines::{MachineKind, NewMachine},
    store::{ActivityStore, MachineStore, PoolStore},
    time::Timestamp,
};
use laravel::axum::http::StatusCode;
use serde_json::json;

async fn add_machine(
    t: &TestApp,
    pool: &domain::pools::Pool,
    name: &str,
    n: u8,
    labels: &[&str],
) -> domain::machines::Machine {
    let new = NewMachine {
        pool_id: pool.id,
        name: name.parse().expect("name"),
        kind: MachineKind::Linux,
        wg_public_key: format!("{n:0>42}A=").parse().expect("key"),
        created_by: None,
        labels: labels.iter().map(|l| l.parse().expect("label")).collect(),
    };
    t.app.store.add_machine(new, Timestamp::now()).await.expect("machine")
}

#[tokio::test]
async fn rules_page_edits_checker_and_default_deny() {
    let t = TestApp::new().await;
    t.sam_with_team().await;
    let uuid = t.create_pool(json!({ "name": "home" })).await;
    let pool = t
        .laravel
        .scope(async || t.app.store.find_pool(uuid.parse::<PoolUuid>().expect("uuid")).await)
        .await
        .expect("db")
        .expect("pool");
    let mac = add_machine(&t, &pool, "mac", 1, &[]).await;
    let db = add_machine(&t, &pool, "db", 2, &["db"]).await;
    let rules = format!("/pools/{uuid}/rules");

    let page = t.visit(&rules).await.json();
    assert_eq!(page["component"], "pools/rules");
    assert_eq!(page["props"]["mode"], "allow_all");
    assert_eq!(page["props"]["cut_off"], json!([["db", "mac"]]), "no rules yet: default-deny would cut them apart");
    assert_eq!(page["props"]["labels"], json!(["db"]));

    // Bad input is refused field by field.
    let bad = json!({ "name": "ssh", "from": "machine:nope", "to": "label:db", "protocol": "tcp", "ports": "22" });
    let res = t.post_json(&rules, bad).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.text().contains("from"));
    let bad = json!({ "name": "ssh", "from": "any", "to": "any", "protocol": "tcp", "ports": "0, 90-80" });
    assert_eq!(t.post_json(&rules, bad).await.status, StatusCode::UNPROCESSABLE_ENTITY);

    let rule = json!({ "name": "ssh from mac", "from": format!("machine:{}", mac.uuid), "to": "label:db", "protocol": "tcp", "ports": "22, 5432" });
    assert!(t.post(&rules, rule.clone()).await.status.is_redirection());
    let page = t.visit(&rules).await.json();
    let row = &page["props"]["rules"][0];
    assert_eq!((row["from"]["label"].as_str(), row["to"]["label"].as_str()), (Some("mac"), Some("label db")));
    assert_eq!(row["ports"], "22, 5432");
    assert_eq!(page["props"]["cut_off"], json!([]), "the rule links them");

    // The checker, in an allow-all pool and then under default-deny.
    let q = |port: u16| format!("{rules}?from={}&to={}&protocol=tcp&port={port}", mac.uuid, db.uuid);
    assert_eq!(t.visit(&q(80)).await.json()["props"]["check"]["allowed"], true);

    // Default-deny needs sudo mode: confirm the password, then it goes through.
    t.new_browser();
    t.post("/login", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    let switch = format!("/pools/{uuid}/access-mode");
    let res = t.request_json("PATCH", &switch, json!({ "mode": "default_deny" })).await;
    assert!(
        !res.status.is_success() && !res.status.is_redirection()
            || res.location().is_some_and(|l| l.contains("confirm")),
        "needs sudo: {}",
        res.status
    );
    assert_eq!(
        t.laravel.scope(async || t.app.store.find_pool(pool.uuid).await).await.expect("db").expect("pool").access_mode,
        AccessMode::AllowAll
    );
    t.post("/account/confirm-password", json!({ "password": PASSWORD })).await;
    assert!(t.request("PATCH", &switch, Some(json!({ "mode": "default_deny" }))).await.status.is_redirection());
    assert_eq!(
        t.laravel.scope(async || t.app.store.find_pool(pool.uuid).await).await.expect("db").expect("pool").access_mode,
        AccessMode::DefaultDeny
    );

    let check = t.visit(&q(80)).await.json()["props"]["check"].clone();
    assert_eq!(
        (check["allowed"].as_bool(), check["text"].as_str()),
        (Some(false), Some("mac can't reach db over TCP 80: no rule allows it"))
    );
    let check = t.visit(&q(22)).await.json()["props"]["check"].clone();
    assert_eq!((check["allowed"].as_bool(), check["rules"].clone()), (Some(true), json!(["ssh from mac"])));
    let fw = t.visit(&rules).await.json()["props"]["firewalls"].clone();
    assert_eq!(fw[0]["tone"], "pending", "no agent has confirmed the rules");

    // Edit, then delete.
    let rule_uuid = t.visit(&rules).await.json()["props"]["rules"][0]["uuid"].as_str().expect("uuid").to_owned();
    let off = json!({ "name": "ssh from mac", "from": "any", "to": "label:db", "protocol": "icmp", "ports": "22", "enabled": false });
    assert!(t.request("PATCH", &format!("{rules}/{rule_uuid}"), Some(off)).await.status.is_redirection());
    let row = t.visit(&rules).await.json()["props"]["rules"][0].clone();
    assert_eq!(
        (row["protocol"].as_str(), row["ports"].as_str(), row["enabled"].as_bool()),
        (Some("icmp"), Some(""), Some(false))
    );
    assert!(t.request("DELETE", &format!("{rules}/{rule_uuid}"), None).await.status.is_redirection());
    assert_eq!(t.request("DELETE", &format!("{rules}/{rule_uuid}"), None).await.status, StatusCode::NOT_FOUND);

    let log = t.app.store.activity(pool.team_id, None, 50).await.expect("log");
    for want in ["access_rule.added", "access_rule.changed", "access_rule.deleted", "pool.access_mode_changed"] {
        assert!(log.iter().any(|e| e.activity.to_columns().expect("columns").0 == want), "{want} logged");
    }
    assert!(log.iter().any(|e| matches!(e.activity, Activity::AccessModeChanged { mode: AccessMode::DefaultDeny })));
}
