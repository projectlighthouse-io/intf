//! The switch's foundation on Laravel (session, CSRF, sign-in, sudo mode, current team,
//! Inertia, validation, carrying toolkit sign-ins over), on test routes under `/_t/` in the
//! `web` group, beside the app's own pages. What the toolkit wrote (argon2 hashes, its session
//! rows and cookies) is written here as it did.

mod common;

use common::{PASSWORD, TestApp};
use laravel::{
    auth::{Auth, Authenticated},
    axum::{
        Json,
        http::StatusCode,
        response::{IntoResponse, Response},
    },
    inertia,
    routing::Router,
    session::Session,
    validation::Valid,
};
use serde_json::{Value, json};
use server::{
    current_team::{CurrentTeam, MaybeTeam, RequireCurrentTeam},
    guard::{self, AuthUser},
    requests::teams::StoreTeam,
    sudo::{self, RecentlyConfirmed},
    web::WebSession,
};

async fn ping() -> &'static str {
    "pong"
}

async fn echo(Json(body): Json<Value>) -> Json<Value> {
    Json(body)
}

async fn me(auth: Auth<AuthUser>) -> laravel::Result<Json<Value>> {
    Ok(Json(json!({ "email": auth.user().await?.map(|u| u.email.clone()) })))
}

async fn session_id(session: Session) -> Json<Value> {
    Json(json!({ "public_id": session.get::<String>(server::sessions::PUBLIC_ID) }))
}

async fn login(auth: Auth<AuthUser>, Json(body): Json<Value>) -> laravel::Result<Response> {
    let email = body["email"].as_str().unwrap_or_default();
    let password = body["password"].as_str().unwrap_or_default();
    let remember = body["remember"].as_bool().unwrap_or(false);
    Ok(match guard::attempt(&auth, email, password, remember).await? {
        Some(user) => Json(json!({ "signed_in": user.email.clone() })).into_response(),
        None => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
    })
}

async fn check(Json(body): Json<Value>) -> laravel::Result<Json<Value>> {
    let user =
        guard::validate(body["email"].as_str().unwrap_or_default(), body["password"].as_str().unwrap_or_default())
            .await?;
    Ok(Json(json!({ "valid": user.is_some() })))
}

async fn sudo_page(RecentlyConfirmed(user): RecentlyConfirmed) -> Json<Value> {
    Json(json!({ "sudo": user.email.clone() }))
}

async fn confirm(_: Authenticated<AuthUser>, session: Session) -> Json<Value> {
    sudo::mark_confirmed(&session);
    Json(json!({ "intended": sudo::intended(&session, "/account") }))
}

async fn team_page(team: CurrentTeam) -> Json<Value> {
    Json(json!({ "team": team.membership.team.name }))
}

async fn maybe_team(MaybeTeam(team): MaybeTeam) -> Json<Value> {
    Json(json!({ "team": team.map(|m| m.team.name) }))
}

async fn make_team(user: Authenticated<AuthUser>, session: Session, Valid(form): Valid<StoreTeam>) -> Response {
    let app = server::framework::state().await.expect("mounted");
    let team = identity::teams::create_team(&app.pool, user.id, form.name.trim()).await.expect("team");
    identity::teams::switch(&app.pool, &WebSession(session), user.id, team.uuid).await.expect("switch");
    server::web::see_other("/_t/team")
}

async fn page(_: MaybeTeam) -> inertia::Page {
    inertia::render("teams/select", inertia::props! { teams => Vec::<Value>::new() })
}

async fn missing() -> laravel::Result<&'static str> {
    laravel::abort!(404)
}

fn routes(route: &mut Router) {
    route.get("/_t/ping", ping);
    route.post("/_t/echo", echo);
    route.get("/_t/me", me);
    route.get("/_t/session", session_id);
    route.post("/_t/login", login);
    route.post("/_t/check", check);
    route.get("/_t/sudo", sudo_page);
    route.post("/_t/sudo", sudo_page);
    route.get("/_t/sudo-middleware", ping).middleware(sudo::RequireConfirmedPassword);
    route.post("/_t/confirm", confirm);
    route.get("/_t/team", team_page);
    route.get("/_t/team-middleware", ping).middleware(RequireCurrentTeam);
    route.get("/_t/maybe-team", maybe_team);
    route.post("/_t/teams", make_team);
    route.get("/_t/page", page);
    route.get("/_t/missing", missing);
}

async fn app() -> TestApp {
    TestApp::with_web_routes(|_| {}, routes).await
}

/// The value a `Set-Cookie` header gives `name`, with its attributes.
fn set_cookie(res: &common::Res, name: &str) -> Option<String> {
    res.headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with(&format!("{name}=")))
        .map(str::to_owned)
}

/// Sam signs up, and the browser forgets its cookies. His password hash is argon2, as the
/// toolkit wrote them before the switch.
async fn sam(t: &TestApp) {
    use argon2::{Argon2, PasswordHasher, password_hash::SaltString};
    t.register_sam().await;
    t.new_browser();
    let salt = SaltString::encode_b64(b"intf-test-salt16").expect("salt");
    let hash = Argon2::default().hash_password(PASSWORD.as_bytes(), &salt).expect("hash").to_string();
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE users SET password_hash = $1 WHERE email = 'sam@example.com'")
            .bind(&hash)
            .execute(p)
            .await
            .map(drop)
    })
    .expect("argon2");
}

/// The toolkit's cookie codec, keyed from APP_KEY.
fn codec(t: &TestApp) -> securecookie::Codec {
    securecookie::Codec::new(
        securecookie::Keys::parse(configured::ExposeSecret::expose_secret(&t.app.cfg.crypt.app_key)).expect("keys"),
    )
}

/// A toolkit session row signed in as `email` and its cookie, as the toolkit wrote them and
/// migration `20261204000100` moved them into Laravel's table (the row's public id in the
/// payload). Returns the row's public id.
async fn toolkit_session(t: &TestApp, email: &str) -> uuid::Uuid {
    let user = t.user_id(email).await;
    let (id, public) = ("toolkit-session-id", uuid::Uuid::now_v7());
    let payload = json!({ "data": { "_auth_id": user, "_token": "t" }, "flash": [], "_public_id": public.to_string() })
        .to_string();
    store::run!(&t.app.pool, |p| {
        sqlx::query("INSERT INTO sessions (id, user_id, payload, last_activity) VALUES ($1, $2, $3, $4)")
            .bind(id)
            .bind(user)
            .bind(&payload)
            .bind(domain::time::Stamp(domain::time::Timestamp::now()))
            .execute(p)
            .await
            .map(drop)
    })
    .expect("toolkit row");
    t.set_cookie("session", &codec(t).encrypt("session", &id).expect("encrypt"));
    public
}

/// Sign in on the Laravel side.
async fn sign_in(t: &TestApp, remember: bool) -> common::Res {
    t.get("/_t/ping").await;
    let res = t
        .post_json("/_t/login", json!({ "email": "SAM@example.com ", "password": PASSWORD, "remember": remember }))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res
}

#[tokio::test]
async fn the_session_cookie_follows_the_session_config() {
    let t = app().await;
    let res = t.get("/_t/ping").await;
    assert_eq!(res.status, StatusCode::OK);
    let cookie = set_cookie(&res, "session").expect("the session cookie, named by [session] cookie_name");
    let lower = cookie.to_ascii_lowercase();
    for attr in ["httponly", "samesite=lax", "secure", "max-age=1209600", "path=/"] {
        assert!(lower.contains(attr), "{attr}: {cookie}");
    }
    let xsrf = set_cookie(&res, "XSRF-TOKEN").expect("XSRF-TOKEN");
    assert!(!xsrf.to_ascii_lowercase().contains("httponly"), "JavaScript reads it: {xsrf}");
    assert!(set_cookie(&res, "intf_session").is_none());

    // The session is a row in `sessions`, with a public id that the session knows.
    let payloads: Vec<String> =
        store::run!(&t.app.pool, |p| sqlx::query_scalar("SELECT payload FROM sessions").fetch_all(p).await)
            .expect("payloads");
    assert_eq!(payloads.len(), 1);
    let stored: Value = serde_json::from_str(&payloads[0]).expect("json");
    assert!(stored[server::sessions::PUBLIC_ID].is_string(), "{stored}");
    let public = t.get("/_t/session").await.json()["public_id"].clone();
    assert!(public.is_string(), "{public}");
}

#[tokio::test]
async fn csrf_takes_the_xsrf_cookie_echoed_in_the_header() {
    let t = app().await;
    t.get("/_t/ping").await;
    let raw = t.cookie("XSRF-TOKEN").expect("XSRF-TOKEN");
    assert!(raw.contains('%'), "Set-Cookie percent-encodes the encrypted value: {raw}");
    let ok = t.post_json("/_t/echo", json!({ "x": 1 })).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text());
    assert_eq!(ok.json()["x"], 1);

    t.set_cookie("XSRF-TOKEN", "forged");
    assert_eq!(t.post_json("/_t/echo", json!({})).await.status.as_u16(), 419, "a wrong token");

    // No header at all: a cookie jar without XSRF-TOKEN, sent by hand.
    let session = t.cookie("session").expect("session");
    let req = laravel::axum::http::Request::post("/_t/echo")
        .header("cookie", format!("session={session}"))
        .header("content-type", "application/json")
        .body(laravel::axum::body::Body::from("{}"))
        .expect("request");
    let res = tower::ServiceExt::oneshot(t.web.clone(), req).await.unwrap_or_else(|e| match e {});
    assert_eq!(res.status().as_u16(), 419, "no token");
}

#[tokio::test]
async fn sign_in_checks_toolkit_hashes_and_moves_them_to_bcrypt() {
    let t = app().await;
    sam(&t).await;
    let hash = || async {
        store::run!(&t.app.pool, |p| {
            sqlx::query_scalar::<_, String>("SELECT password_hash FROM users WHERE email = 'sam@example.com'")
                .fetch_one(p)
                .await
        })
        .expect("hash")
    };
    assert!(hash().await.starts_with("$argon2"), "the toolkit wrote argon2");

    t.get("/_t/ping").await;
    let wrong = t.post_json("/_t/check", json!({ "email": "sam@example.com", "password": "nope nope nope" })).await;
    assert_eq!(wrong.json()["valid"], false);
    let nobody = t.post_json("/_t/check", json!({ "email": "eve@example.com", "password": PASSWORD })).await;
    assert_eq!(nobody.json()["valid"], false);
    let right = t.post_json("/_t/check", json!({ "email": "sam@example.com", "password": PASSWORD })).await;
    assert_eq!(right.json()["valid"], true);
    assert_eq!(t.get("/_t/me").await.json()["email"], Value::Null, "validate doesn't sign in");
    assert!(hash().await.starts_with("$2y$"), "rehashed with bcrypt");

    let before = t.cookie("session");
    sign_in(&t, false).await;
    assert_ne!(t.cookie("session"), before, "a new session id at sign-in");
    assert_eq!(t.get("/_t/me").await.json()["email"], "sam@example.com");
    assert!(t.cookie("remember_web").is_none());
}

#[tokio::test]
async fn sign_in_keeps_the_browser_list_id() {
    let t = app().await;
    sam(&t).await;
    t.get("/_t/ping").await;
    let before = t.get("/_t/session").await.json()["public_id"].clone();
    sign_in(&t, false).await;
    assert_eq!(t.get("/_t/session").await.json()["public_id"], before);
}

#[tokio::test]
async fn remember_me_is_laravels_remember_web_cookie() {
    let t = app().await;
    sam(&t).await;
    sign_in(&t, true).await;
    let remember = t.cookie("remember_web").expect("remember_web");
    t.new_browser();
    t.set_cookie("remember_web", &remember);
    assert_eq!(t.get("/_t/me").await.json()["email"], "sam@example.com", "the cookie signs the browser in");
}

#[tokio::test]
async fn sudo_mode_sends_pages_to_confirm_and_remembers_where_they_were() {
    let t = app().await;
    sam(&t).await;

    let guest = t.request_json("GET", "/_t/sudo", json!(null)).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "a guest");

    sign_in(&t, false).await;
    let page = t.visit("/_t/sudo?tab=2").await;
    assert_eq!(page.status, StatusCode::SEE_OTHER);
    assert_eq!(page.location(), Some(sudo::CONFIRM_PATH));
    let json = t.request_json("GET", "/_t/sudo", json!(null)).await;
    assert_eq!(json.status, StatusCode::LOCKED);
    let middleware = t.visit("/_t/sudo-middleware").await;
    assert_eq!(middleware.location(), Some(sudo::CONFIRM_PATH), "the middleware too");

    // A form post remembers the same-origin page it came from.
    let form = t
        .send_headers(
            "POST",
            "/_t/sudo",
            Some(json!({})),
            true,
            &[("referer", "http://localhost:3000/account/security".into()), ("host", "localhost:3000".into())],
        )
        .await;
    assert_eq!(form.location(), Some(sudo::CONFIRM_PATH));

    let confirmed = t.post_json("/_t/confirm", json!({})).await;
    assert_eq!(confirmed.json()["intended"], "/account/security", "the last page turned away");
    assert_eq!(t.post_json("/_t/confirm", json!({})).await.json()["intended"], "/account", "taken once");
    let page = t.visit("/_t/sudo").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text());
    assert_eq!(page.json()["sudo"], "sam@example.com");
    assert_eq!(t.visit("/_t/sudo-middleware").await.status, StatusCode::OK);
}

#[tokio::test]
async fn sudo_mode_lasts_fifteen_minutes() {
    let t = app().await;
    sam(&t).await;
    sign_in(&t, false).await;
    t.post_json("/_t/confirm", json!({})).await;
    assert_eq!(t.visit("/_t/sudo").await.status, StatusCode::OK);
    // Back-date the stamp in the stored session.
    let stale =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("now").as_secs())
            .expect("secs")
            - 15 * 60;
    let rows: Vec<(String, String)> = store::run!(&t.app.pool, |p| {
        sqlx::query_as("SELECT id, payload FROM sessions WHERE user_id IS NOT NULL").fetch_all(p).await
    })
    .expect("rows");
    for (id, payload) in rows {
        let mut data: Value = serde_json::from_str(&payload).expect("json");
        data[sudo::CONFIRMED_AT] = stale.into();
        store::run!(&t.app.pool, |p| {
            sqlx::query("UPDATE sessions SET payload = $1 WHERE id = $2")
                .bind(data.to_string())
                .bind(&id)
                .execute(p)
                .await
                .map(drop)
        })
        .expect("back-dated");
    }
    assert_eq!(t.visit("/_t/sudo").await.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_current_team_is_required_where_asked() {
    let t = app().await;
    sam(&t).await;
    sign_in(&t, false).await;

    let page = t.visit("/_t/team?x=1").await;
    assert_eq!(page.status, StatusCode::SEE_OTHER);
    assert_eq!(page.location(), Some(identity::teams::CREATE_PATH), "no team yet");
    let json = t.request_json("GET", "/_t/team", json!(null)).await;
    assert_eq!(json.status, StatusCode::CONFLICT);
    assert_eq!(json.json(), json!({ "error": "team_required" }));
    assert_eq!(t.visit("/_t/team-middleware").await.location(), Some(identity::teams::CREATE_PATH));
    assert_eq!(t.visit("/_t/maybe-team").await.json()["team"], Value::Null);

    let made = t.post("/_t/teams", json!({ "name": "Sam's lab" })).await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.text());
    assert_eq!(t.visit("/_t/team").await.json()["team"], "Sam's lab");
    assert_eq!(t.visit("/_t/team-middleware").await.text(), "pong");
    assert_eq!(t.visit("/_t/maybe-team").await.json()["team"], "Sam's lab");

    // The pick lives in the session and in users.current_team_id: a new sign-in lands on it.
    t.new_browser();
    sign_in(&t, false).await;
    assert_eq!(t.visit("/_t/team").await.json()["team"], "Sam's lab");

    // A user with teams but no pick goes to the picker.
    store::run!(&t.app.pool, |p| sqlx::query("UPDATE users SET current_team_id = NULL").execute(p).await.map(drop))
        .expect("clear");
    t.new_browser();
    sign_in(&t, false).await;
    assert_eq!(t.visit("/_t/team").await.location(), Some(identity::teams::SELECT_PATH));
}

#[tokio::test]
async fn pages_carry_the_page_object_and_shared_props() {
    let t = app().await;
    sam(&t).await;
    sign_in(&t, false).await;
    t.post("/_t/teams", json!({ "name": "Sam's lab" })).await;

    let res = t.visit("/_t/page").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let page = res.json();
    assert_eq!(page["component"], "teams/select");
    assert_eq!(page["url"], "/_t/page");
    assert!(page["version"].is_string());
    assert_eq!(page["props"]["teams"], json!([]));
    assert_eq!(page["props"]["user"]["email"], "sam@example.com");
    assert_eq!(page["props"]["user"]["initials"], "SA");
    assert_eq!(page["props"]["team"]["name"], "Sam's lab");
    assert_eq!(page["props"]["team"]["can_open_terminals"], true);
    assert_eq!(page["props"]["panel_host"], "localhost:3000");
    assert_eq!(page["props"]["pools"], json!([]));
    assert!(page["props"]["commit"].is_string());
    assert!(page["props"]["errors"].is_object(), "Inertia's errors prop");
    assert!(page["props"].get("palette").is_none(), "only when asked for");

    let partial = t.visit_partial("/_t/page", "teams/select", "palette").await.json();
    assert_eq!(partial["props"]["palette"], json!([]), "{partial}");

    let html = t.get("/_t/page").await.text();
    assert!(html.contains(r#"<script data-page="app" type="application/json">"#), "{html}");
    assert!(html.contains(r#"<div id="app"></div>"#));
    assert!(!html.contains("{{"), "the template is filled: {html}");

    let stale = t.send_headers("GET", "/_t/page", None, true, &[("x-inertia-version", "old".into())]).await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "an old build reloads");
}

#[tokio::test]
async fn errors_render_the_error_page() {
    let t = app().await;
    let res = t.visit("/_t/missing").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.text());
    let page = res.json();
    assert_eq!(page["component"], "errors/show");
    assert_eq!(page["props"]["status"], 404);
    assert_eq!(page["props"]["request"], "GET /_t/missing");
    assert_eq!(page["props"]["back"]["href"], "/");
    let json = t.request_json("GET", "/_t/missing", json!(null)).await;
    assert_eq!(json.status, StatusCode::NOT_FOUND);
    assert!(json.json().get("component").is_none(), "JSON clients get JSON");
}

#[tokio::test]
async fn validation_keeps_field_names_and_messages() {
    let t = app().await;
    sam(&t).await;
    sign_in(&t, false).await;

    let blank = t.post_json("/_t/teams", json!({ "name": " " })).await;
    assert_eq!(blank.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(blank.json()["errors"], json!({ "name": ["This field is required."] }));
    let long = t.post_json("/_t/teams", json!({ "name": "x".repeat(81) })).await;
    assert_eq!(long.json()["errors"], json!({ "name": ["Must be at most 80 characters."] }));

    // An Inertia form goes back where it came from, the errors on the next page.
    let back =
        t.send_headers("POST", "/_t/teams", Some(json!({ "name": "" })), true, &[("referer", "/_t/page".into())]).await;
    assert!(back.status.is_redirection(), "{} {}", back.status, back.text());
    assert_eq!(back.location(), Some("/_t/page"));
    let page = t.visit("/_t/page").await.json();
    assert_eq!(page["props"]["errors"], json!({ "name": "This field is required." }), "{page}");
    assert_eq!(t.visit("/_t/page").await.json()["props"]["errors"], json!({}), "once");
}

#[tokio::test]
async fn toolkit_sessions_carry_over() {
    let t = app().await;
    // Signed in by the toolkit: its session cookie and row.
    t.register_sam().await;
    t.new_browser();
    store::run!(&t.app.pool, |p| sqlx::query("DELETE FROM sessions").execute(p).await.map(drop)).expect("clean");
    let public = toolkit_session(&t, "sam@example.com").await;
    let toolkit = t.cookie("session").expect("the toolkit's session cookie");

    let res = t.get("/_t/me").await;
    assert_eq!(res.json()["email"], "sam@example.com", "signed in on Laravel");
    assert_ne!(t.cookie("session"), Some(toolkit), "Laravel's session cookie replaces the toolkit's");
    assert_eq!(t.get("/_t/session").await.json()["public_id"], public.to_string(), "the browser list id stays");
    let rows: i64 =
        store::run!(&t.app.pool, |p| sqlx::query_scalar("SELECT COUNT(*) FROM sessions").fetch_one(p).await)
            .expect("count");
    assert_eq!(rows, 1, "the toolkit's row is gone");
    assert_eq!(t.get("/_t/me").await.json()["email"], "sam@example.com", "and stays signed in");
}

#[tokio::test]
async fn toolkit_remember_cookies_carry_over() {
    let t = app().await;
    t.register_sam().await;
    t.new_browser();
    // The toolkit's remember cookie: signed `(user id, token)`, the token in `users`.
    let user = t.user_id("sam@example.com").await;
    store::run!(&t.app.pool, |p| {
        sqlx::query("UPDATE users SET remember_token = 'toolkit-token' WHERE id = $1")
            .bind(user)
            .execute(p)
            .await
            .map(drop)
    })
    .expect("token");
    let remember = codec(&t).sign("remember", &(json!(user), "toolkit-token")).expect("sign");

    // A browser with only the remember cookie left.
    t.new_browser();
    t.set_cookie("remember", &remember);
    let res = t.get("/_t/me").await;
    assert_eq!(res.json()["email"], "sam@example.com");
    assert!(t.cookie("remember").is_none(), "the old cookie is expired");
    assert!(t.cookie("remember_web").is_some(), "Laravel's remember cookie instead");

    // A forged token signs nobody in.
    t.new_browser();
    t.set_cookie("remember", &codec(&t).sign("remember", &(json!(user), "not the token")).expect("sign"));
    assert_eq!(t.get("/_t/me").await.json()["email"], Value::Null);
}
