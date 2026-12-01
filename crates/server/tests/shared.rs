//! Props every page gets: user, team, pools, panel host, commit; the palette on request.

mod common;

use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn pages_carry_the_shared_props() {
    let t = TestApp::new().await;
    let guest = t.visit("/login").await.json();
    assert!(guest["props"]["user"].is_null());
    assert_eq!(guest["props"]["panel_host"], "localhost:3000");
    assert!(guest["props"]["commit"].as_str().is_some_and(|c| !c.is_empty()));

    t.sam_with_team().await;
    let pool = t.create_pool(json!({ "name": "home" })).await;
    let page = t.visit("/account").await.json();
    let props = &page["props"];
    assert_eq!(props["user"]["initials"], "SA");
    assert_eq!(props["user"]["email"], "sam@example.com");
    assert_eq!(props["team"]["name"], "Sam's lab");
    assert_eq!(props["pools"][0]["uuid"], pool);
    assert_eq!(props["features"]["alerts"], true);
    assert_eq!(props["unread_notifications"], 0);
    assert!(props.get("palette").is_none(), "only when asked");
    assert_eq!(props["pool"]["uuid"], pool, "the account page sits under the first pool");

    let partial = t.visit_partial(&format!("/pools/{pool}"), "pools/show", "palette").await.json();
    assert!(partial["props"]["palette"].is_array(), "{partial}");
}
