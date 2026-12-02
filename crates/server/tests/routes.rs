//! The route table, across Laravel's router and the toolkit routes behind its fallback, must
//! match `tests/fixtures/routes.txt`: moving a route between them must not drop, add or change
//! one. Run with `UPDATE_ROUTES=1` to rewrite the file after a deliberate change.
//! Route names aren't part of it: Laravel for Rust identifies routes by their handler. The
//! toolkit handlers still redirect by name (`Redirect::to_route("login")`, eight targets, all
//! sign-in and account routes); those names go when those routes move.

mod common;

use std::collections::BTreeSet;

#[tokio::test]
async fn route_table_matches_the_snapshot() {
    // Every optional route on: both sign-in providers.
    let provider = |name: &str| socialite::ProviderConfig {
        client_id: "id".into(),
        client_secret: "secret".into(),
        redirect_url: format!("http://localhost:3000/auth/{name}/callback"),
        scopes: None,
        base_url: None,
    };
    let t = common::TestApp::with(|c| {
        c.socialite.github = Some(provider("github"));
        c.socialite.google = Some(provider("google"));
    })
    .await;
    let mut table = BTreeSet::new();
    for r in t.routes.table() {
        // The toolkit's "not found" page catches everything else; it isn't a route.
        if r.path != "/{*path}" {
            table.insert(format!("{} {}", r.method, r.path));
        }
    }
    for r in t.laravel.routes().iter() {
        if r.uri.contains("{fallback}") {
            continue;
        }
        for m in r.methods.iter().filter(|m| m.as_str() != "HEAD") {
            table.insert(format!("{m} {}", r.uri));
        }
    }
    let now = table.into_iter().collect::<Vec<_>>().join("\n") + "\n";

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/routes.txt");
    if std::env::var_os("UPDATE_ROUTES").is_some() {
        std::fs::write(path, &now).expect("write the snapshot");
    }
    let want = std::fs::read_to_string(path).expect("tests/fixtures/routes.txt (UPDATE_ROUTES=1 writes it)");
    if now != want {
        let (a, b): (BTreeSet<_>, BTreeSet<_>) = (want.lines().collect(), now.lines().collect());
        let gone: Vec<_> = a.difference(&b).collect();
        let new: Vec<_> = b.difference(&a).collect();
        panic!("route table changed\n  gone: {gone:?}\n  new:  {new:?}\nUPDATE_ROUTES=1 if that's deliberate");
    }
}
