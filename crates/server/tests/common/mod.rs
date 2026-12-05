//! A test harness: the real route table on a migrated in-memory database, and a client
//! that keeps cookies and echoes the CSRF token like the Inertia client does.
#![allow(dead_code)] // each test file uses a different part

#[path = "../../../store/tests/common/stale_databases.rs"]
mod stale_databases;

use std::{collections::HashMap, sync::Mutex, time::Duration};

use http_body_util::BodyExt;
use laravel::axum::http::{HeaderMap, Request, StatusCode, header};
use server::{
    config::{AppConfig, Config, CryptConfig, DatabaseConfig, LogFormat, LoggingConfig, ServerConfig},
    database,
    rate_limit::{Feature, KeySpec, Per, RateLimit},
    state::App,
};

/// A config for tests: in-memory SQLite, log mailer, generous limits.
pub fn config() -> Config {
    Config {
        app: AppConfig { name: "intf".into(), url: "http://localhost:3000".into() },
        server: ServerConfig {
            addr: "127.0.0.1:0".parse().expect("addr"),
            hsts: false,
            trusted_proxies: vec![],
            secure_cookies: true,
            dev_origin: None,
            // Tests run in crates/server; the frontend lives at the workspace root.
            root: concat!(env!("CARGO_MANIFEST_DIR"), "/../..").into(),
            drain_grace: Duration::from_secs(1),
        },
        accounts: Default::default(),
        socialite: Default::default(),
        agents: Default::default(),
        // Tests post to webhook servers on 127.0.0.1.
        alerts: server::config::AlertsConfig { allow_private_targets: true },
        backup: Default::default(),
        session: server::config::SessionConfig::default(),
        database: DatabaseConfig {
            url: "sqlite::memory:".into(),
            busy_timeout: Duration::from_secs(1),
            // One connection: each in-memory connection is its own database.
            pool: server::config::PoolConfig { max_connections: 1, ..server::config::PoolConfig::default() },
        },
        logging: LoggingConfig { filter: "off".into(), format: LogFormat::Pretty },
        mail: server::mailer::MailConfig { url: "memory".into(), ..Default::default() },
        crypt: CryptConfig { app_key: crypt::Keys::generate().into() },
        rate_limits: Feature::ALL
            .iter()
            .map(|&f| {
                (f, RateLimit { per: Per::Minute, max: 100, by: KeySpec::try_from("ip".to_owned()).expect("spec") })
            })
            .collect(),
    }
}

/// `TEST_DATABASE_URL=postgres://…` runs the server tests on Postgres: a fresh database
/// named `intf_t_…` per test (`make test-pg` drops old ones). Otherwise in-memory SQLite.
async fn postgres_database() -> Option<String> {
    let url = std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres"))?;
    let admin = sqlx::PgPool::connect(&url).await.expect("admin connect");
    stale_databases::drop_stale(&admin).await;
    let name = format!("intf_t_{}", uuid::Uuid::now_v7().simple());
    sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}")))
        .execute(&admin)
        .await
        .expect("a fresh database");
    admin.close().await;
    let base = url.rsplit_once('/').map_or(url.as_str(), |(b, _)| b).to_owned();
    Some(format!("{base}/{name}"))
}

/// The app under test.
pub struct TestApp {
    /// The asset version Inertia visits must carry, as the browser client does.
    version: String,
    pub app: App,
    /// Every mail the app sent.
    pub mail: server::mailer::Outbox,
    /// The Laravel application, as `intf serve` runs it: it owns the database pool, and its
    /// router is what `request` and friends go through.
    pub laravel: laravel::Application,
    pub web: laravel::axum::Router,
    cookies: Mutex<HashMap<String, String>>,
    /// The SQLite file this app made, removed on drop.
    db_file: Option<std::path::PathBuf>,
}

impl Drop for TestApp {
    fn drop(&mut self) {
        if let Some(f) = &self.db_file {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", f.display()));
            }
        }
    }
}

/// A response with its body read.
pub struct Res {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Res {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text()))
    }

    pub fn location(&self) -> Option<&str> {
        self.headers.get(header::LOCATION).and_then(|v| v.to_str().ok())
    }
}

/// The first link in the last mail to `to`.
pub fn link_in_last_mail(t: &TestApp, to: &str) -> String {
    let mail = t.mail.sent().into_iter().rev().find(|m| m.to == to).unwrap_or_else(|| panic!("no mail to {to}"));
    let start = mail.text.find("http").expect("a link");
    let rest = &mail.text[start..];
    let end = rest.find([')', ' ', '\n']).unwrap_or(rest.len());
    rest[..end].to_owned()
}

/// The path (and query) of an absolute link.
pub fn path_of(link: &str) -> String {
    let after_scheme = link.split_once("://").map_or(link, |(_, rest)| rest);
    after_scheme.find('/').map_or("/".to_owned(), |i| after_scheme[i..].to_owned())
}

pub const PASSWORD: &str = "correct horse battery";

impl TestApp {
    /// Sam, signed in, with a team "Sam's lab" as the current team.
    pub async fn sam_with_team(&self) {
        self.register_sam().await;
        let res = self.post("/teams", serde_json::json!({ "name": "Sam's lab" })).await;
        assert!(res.status.is_redirection(), "team: {}", res.text());
    }

    /// Eve signs up in a new browser (needs `accounts.registration_open`). Signed in as Eve.
    pub async fn register_eve(&self) {
        self.new_browser();
        let res = self
            .post(
                "/register",
                serde_json::json!({ "name": "Eve", "email": "eve@example.com", "password": PASSWORD, "terms": true }),
            )
            .await;
        assert!(res.status.is_redirection(), "register eve: {} {}", res.status, res.text());
    }

    /// The id of the user with `email`.
    pub async fn user_id(&self, email: &str) -> i64 {
        store::run!(&self.app.pool, |p| {
            sqlx::query_scalar("SELECT id FROM users WHERE email = $1").bind(email).fetch_one(p).await
        })
        .expect("user")
    }

    /// Put `email` in the team named `team` with `role` (`owner`, `admin` or `member`), as
    /// rows: the same however teams are implemented.
    pub async fn add_member(&self, email: &str, team: &str, role: &str) {
        let user = self.user_id(email).await;
        store::run!(&self.app.pool, |p| {
            sqlx::query(
                "INSERT INTO team_members (team_id, user_id, role) SELECT id, $1, $2 FROM teams WHERE name = $3",
            )
            .bind(user)
            .bind(role)
            .bind(team)
            .execute(p)
            .await
            .map(drop)
        })
        .expect("membership");
    }

    /// Take `email` out of every team.
    pub async fn remove_memberships(&self, email: &str) {
        let user = self.user_id(email).await;
        store::run!(&self.app.pool, |p| {
            sqlx::query("DELETE FROM team_members WHERE user_id = $1").bind(user).execute(p).await.map(drop)
        })
        .expect("removed");
    }

    /// Create a pool through the UI route; returns its uuid.
    pub async fn create_pool(&self, body: serde_json::Value) -> String {
        let res = self.post("/pools", body).await;
        let to = res.location().unwrap_or_else(|| panic!("pool: {} {}", res.status, res.text())).to_owned();
        to.trim_start_matches("/pools/").to_owned()
    }

    /// Register Sam (the first account) and stay signed in.
    pub async fn register_sam(&self) -> Res {
        let res = self
            .post(
                "/register",
                serde_json::json!({ "name": "Sam", "email": "sam@example.com", "password": PASSWORD, "terms": true }),
            )
            .await;
        assert!(res.status.is_redirection(), "register: {} {}", res.status, res.text());
        res
    }

    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    /// Change the test config before the app starts.
    pub async fn with(change: impl FnOnce(&mut Config)) -> Self {
        Self::with_web_routes(change, |_| {}).await
    }

    /// Also register Laravel `web` routes (for the switch's foundation tests, under a test-only
    /// path, beside the app's own pages).
    pub async fn with_web_routes(
        change: impl FnOnce(&mut Config),
        web: impl FnOnce(&mut laravel::routing::Router) + 'static,
    ) -> Self {
        let mut cfg = config();
        change(&mut cfg);
        let mut db_file = None;
        if let Some(url) = postgres_database().await {
            cfg.database.url = url;
            cfg.database.pool.max_connections = 5;
        } else if cfg.database.url == "sqlite::memory:" {
            // A file with several connections, not one in-memory connection: Laravel keeps a
            // connection checked out for a moment after each model query, and with a single one
            // the next raw query would wait for it.
            let file = std::env::temp_dir().join(format!("intf-server-{}.db", uuid::Uuid::now_v7().simple()));
            cfg.database.url = format!("sqlite://{}", file.display());
            cfg.database.pool.max_connections = 4;
            db_file = Some(file);
        }
        let laravel = server::framework::configure(&cfg)
            .expect("configure")
            .with_routing(move |routing, _| {
                routing.web(web);
            })
            // bcrypt's cheapest cost: these tests hash and check passwords often.
            .with_config(|config, _| config.hashing.rounds = 4)
            .create();
        let app = laravel
            .scope(async || {
                let db = database::pool(&cfg.database).await.expect("db");
                database::migrate(&db).await.expect("migrate");
                App::new(cfg, db).expect("app")
            })
            .await;
        let version = server::vite::Vite::load(app.cfg.server.root.join("public"), &["resources/js/app.ts"])
            .map(|v| v.manifest_hash().to_owned())
            .unwrap_or_default();
        server::framework::mount(&laravel, app.clone()).await;
        let mail = (*laravel.resolve::<server::mailer::Outbox>().await).clone();
        laravel.boot().await.expect("boot");
        let web = laravel.clone().into_router();
        Self { version, app, mail, laravel, web, cookies: Mutex::new(HashMap::new()), db_file }
    }

    /// Serve the app on a local port, as `intf serve` would. Returns `http://127.0.0.1:port`.
    pub async fn listen(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (laravel, web) = (self.laravel.clone(), self.web.clone());
        tokio::spawn(async move {
            laravel
                .scope(async || {
                    server::serve::serve(listener, web, std::future::pending(), Duration::from_secs(1)).await
                })
                .await
        });
        format!("http://{addr}")
    }

    /// Forget every cookie: a new browser.
    pub fn new_browser(&self) {
        self.cookies.lock().expect("lock").clear();
    }

    /// Every cookie, as a `Cookie` header value.
    pub fn cookie_header(&self) -> String {
        self.cookies.lock().expect("lock").iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.lock().expect("lock").get(name).cloned()
    }

    /// This browser's cookies, to come back to it with [`set_jar`](Self::set_jar).
    pub fn jar(&self) -> HashMap<String, String> {
        self.cookies.lock().expect("lock").clone()
    }

    /// Switch to the browser whose cookies are `jar`.
    pub fn set_jar(&self, jar: HashMap<String, String>) {
        *self.cookies.lock().expect("lock") = jar;
    }

    /// Put a cookie in this browser by hand (a replayed or forged one).
    pub fn set_cookie(&self, name: &str, value: &str) {
        self.cookies.lock().expect("lock").insert(name.to_owned(), value.to_owned());
    }

    /// A plain GET, as a browser's first visit.
    pub async fn get(&self, path: &str) -> Res {
        self.send("GET", path, None, false).await
    }

    /// A GET as an Inertia visit (JSON page object).
    pub async fn visit(&self, path: &str) -> Res {
        self.send("GET", path, None, true).await
    }

    /// An Inertia partial reload asking only for `only` (comma-separated prop names).
    pub async fn visit_partial(&self, path: &str, component: &str, only: &str) -> Res {
        let extra =
            [("x-inertia-partial-data", only.to_owned()), ("x-inertia-partial-component", component.to_owned())];
        self.send_with("GET", path, None, true, &extra).await
    }

    /// An Inertia form post with JSON, CSRF token included.
    pub async fn post(&self, path: &str, json: serde_json::Value) -> Res {
        self.send("POST", path, Some(json), true).await
    }

    /// A JSON API-style post (no Inertia header): validation failures are a 422 body.
    pub async fn post_json(&self, path: &str, json: serde_json::Value) -> Res {
        self.send("POST", path, Some(json), false).await
    }

    /// Any method with JSON, as an API client (validation failures are a 422 body).
    pub async fn request_json(&self, method: &str, path: &str, json: serde_json::Value) -> Res {
        self.send(method, path, Some(json), false).await
    }

    /// Any method, as an Inertia request with the CSRF token.
    pub async fn request(&self, method: &str, path: &str, json: Option<serde_json::Value>) -> Res {
        self.send(method, path, json, true).await
    }

    async fn send(&self, method: &str, path: &str, json: Option<serde_json::Value>, inertia: bool) -> Res {
        self.send_with(method, path, json, inertia, &[]).await
    }

    /// Any request with extra headers (`User-Agent`, `Referer`, `X-Forwarded-For`, ...).
    pub async fn send_headers(
        &self,
        method: &str,
        path: &str,
        json: Option<serde_json::Value>,
        inertia: bool,
        extra: &[(&str, String)],
    ) -> Res {
        self.send_with(method, path, json, inertia, extra).await
    }

    async fn send_with(
        &self,
        method: &str,
        path: &str,
        json: Option<serde_json::Value>,
        inertia: bool,
        extra: &[(&str, String)],
    ) -> Res {
        // A first GET gets the XSRF-TOKEN cookie, as a page load would.
        if method != "GET" && self.cookie("XSRF-TOKEN").is_none() {
            Box::pin(self.send("GET", "/login", None, false)).await;
        }
        let mut req = Request::builder().method(method).uri(path);
        let jar = self.cookies.lock().expect("lock").clone();
        if !jar.is_empty() {
            let cookie = jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
            req = req.header(header::COOKIE, cookie);
        }
        if let Some(token) = jar.get("XSRF-TOKEN") {
            req = req.header("x-xsrf-token", token);
        }
        for (name, value) in extra {
            req = req.header(*name, value);
        }
        if inertia {
            req = req.header("x-inertia", "true").header("x-inertia-version", &self.version);
        } else {
            req = req.header(header::ACCEPT, "application/json");
        }
        let body = match json {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                laravel::axum::body::Body::from(serde_json::to_vec(&v).expect("json"))
            }
            None => laravel::axum::body::Body::empty(),
        };
        let mut req = req.body(body).expect("request");
        let peer: std::net::SocketAddr = "127.0.0.1:50000".parse().expect("addr");
        req.extensions_mut().insert(laravel::axum::extract::ConnectInfo(peer));
        let res = tower::ServiceExt::oneshot(self.web.clone(), req).await.unwrap_or_else(|e| match e {});
        self.keep_cookies(res.headers());
        let (parts, body) = res.into_parts();
        let body = body.collect().await.expect("body").to_bytes().to_vec();
        Res { status: parts.status, headers: parts.headers, body }
    }

    fn keep_cookies(&self, headers: &HeaderMap) {
        let mut jar = self.cookies.lock().expect("lock");
        for v in headers.get_all(header::SET_COOKIE) {
            let Some((pair, attrs)) = v.to_str().ok().map(|s| s.split_once(';').unwrap_or((s, ""))) else {
                continue;
            };
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            let expired = attrs.to_ascii_lowercase().contains("max-age=0") || value.is_empty();
            if expired {
                jar.remove(name.trim());
            } else {
                jar.insert(name.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
}
