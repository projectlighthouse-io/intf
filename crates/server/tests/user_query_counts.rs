//! How many SQL statements each `UserStore` method (and the `users` writes in `sessions`) sends,
//! per driver: the N+1 guard for the sign-in tables, as `crates/store/QUERY_COUNTS.md` is for
//! the store traits. A test binary of its own: the counter is process-wide, so it counts one
//! call at a time with nothing else running. Fails when a method sends more than recorded in
//! `EXPECTED`. `-- --nocapture` prints the counts.

mod common;

use std::sync::{
    OnceLock,
    atomic::{AtomicUsize, Ordering},
};

use common::TestApp;
use server::{api_tokens::Scope, social::SocialUser, users::UserStore};

/// `(method, SQLite, Postgres)`: the counts before the models (v0.2.0's raw SQL), except where a
/// model version sends more for a reason: `create_if` (and so a new social account) checks for an
/// account and creates one in a write-locked transaction (the lock is one statement on both
/// drivers, and Postgres adds a transaction statement).
const EXPECTED: &[(&str, usize, usize)] = &[
    ("create_if", 3, 4),
    ("any", 1, 1),
    ("by_email", 1, 1),
    ("by_id", 1, 1),
    ("store_password_hash", 1, 1),
    ("store_remember_token", 1, 1),
    ("forget_remember_token", 1, 1),
    ("set_name", 1, 1),
    ("password_changed", 1, 1),
    ("reset_link_token", 4, 5),
    ("reset_password", 4, 4),
    ("last_verification_at", 1, 1),
    ("verification_token", 3, 4),
    ("verify_email", 6, 7),
    ("create_api_token", 1, 1),
    ("api_tokens", 1, 1),
    ("revoke_api_token", 1, 1),
    ("find_or_create_social (link)", 2, 2),
    ("find_or_create_social (linked)", 2, 2),
    ("by_social", 1, 1),
    ("social_providers", 1, 1),
    ("unlink_social", 2, 2),
    ("find_or_create_social (verified email)", 3, 3),
    ("find_or_create_social (new account)", 6, 7),
    ("sessions::end_others", 2, 2),
];

static STATEMENTS: AtomicUsize = AtomicUsize::new(0);

/// Counts `sqlx::query` events: one per statement, raw sqlx and Laravel's alike.
struct Statements;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" && !is_type_lookup(event) {
            STATEMENTS.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Whether `event` is sqlx resolving a Postgres type it doesn't know (`CITEXT`, `tsvector`):
/// once per connection and type, so not part of what a method sends per call.
fn is_type_lookup(event: &tracing::Event<'_>) -> bool {
    struct Sql(bool);
    impl tracing::field::Visit for Sql {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "db.statement" || field.name() == "summary" {
                self.0 |= format!("{value:?}").contains("pg_type.oid");
            }
        }
    }
    let mut sql = Sql(false);
    event.record(&mut sql);
    sql.0
}

fn install_counter() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        use tracing_subscriber::layer::SubscriberExt;
        let subscriber = tracing_subscriber::registry().with(Statements);
        tracing::subscriber::set_global_default(subscriber).expect("no other tracing subscriber");
    });
}

async fn count<T>(work: impl Future<Output = T>) -> (T, usize) {
    let before = STATEMENTS.load(Ordering::SeqCst);
    let out = work.await;
    (out, STATEMENTS.load(Ordering::SeqCst) - before)
}

fn github(id: &str, email: &str) -> SocialUser {
    SocialUser {
        provider: "github",
        id: id.into(),
        name: Some("Sam".into()),
        username: Some("sam".into()),
        email: Some(email.into()),
        email_verified: Some(true),
        avatar: None,
        token: "t".into(),
        refresh_token: None,
    }
}

/// Every method once, for the user `sam{n}@example.com`, as `(method, statements)`.
async fn pass(pool: &store::Pool, n: u32) -> Vec<(&'static str, usize)> {
    let users = UserStore { pool: pool.clone() };
    let (email, new) = (format!("sam{n}@example.com"), format!("new{n}@example.com"));
    let id = |i: u32| format!("{n}-{i}");
    let mut counts = Vec::new();
    macro_rules! counted {
        ($name:literal, $call:expr) => {{
            let (out, n) = count($call).await;
            counts.push(($name, n));
            out
        }};
    }
    let sam = counted!("create_if", users.create_if("Sam", &email, "hash", true)).expect("db").expect("created");
    counted!("any", users.any()).expect("db");
    counted!("by_email", users.by_email(&email.to_uppercase())).expect("db").expect("sam");
    counted!("by_id", users.by_id(sam.id)).expect("db").expect("sam");
    counted!("store_password_hash", users.store_password_hash(sam.id, "hash2")).expect("db");
    counted!("store_remember_token", users.store_remember_token(sam.id, "remember")).expect("db");
    counted!("forget_remember_token", users.forget_remember_token(sam.id)).expect("db");
    counted!("set_name", users.set_name(sam.id, "Samuel")).expect("db");
    counted!("password_changed", users.password_changed(sam.id, 1)).expect("db");

    let (_, token) = counted!("reset_link_token", users.reset_link_token(&email)).expect("reset");
    counted!("reset_password", users.reset_password(&email, &token, "hash3")).expect("reset");

    counted!("last_verification_at", users.last_verification_at(sam.id)).expect("db");
    let token = counted!("verification_token", users.verification_token(&sam, None)).expect("link");
    let sam = counted!("verify_email", users.verify_email(&token)).expect("verified");

    counted!("create_api_token", users.create_api_token(&sam, "cli", &[Scope::PoolsRead], None)).expect("token");
    let tokens = counted!("api_tokens", users.api_tokens(sam.id)).expect("db");
    counted!("revoke_api_token", users.revoke_api_token(sam.id, tokens[0].uuid)).expect("db");

    let other = github(&id(1), "x@example.com");
    counted!("find_or_create_social (link)", users.find_or_create_social(&other, Some(&sam), true, false))
        .expect("linked");
    counted!("find_or_create_social (linked)", users.find_or_create_social(&other, None, false, false))
        .expect("linked");
    counted!("by_social", users.by_social("github", &id(1))).expect("db").expect("sam");
    counted!("social_providers", users.social_providers(sam.id)).expect("db");
    counted!("unlink_social", users.unlink_social(&sam, "github", 0)).expect("unlinked");
    counted!(
        "find_or_create_social (verified email)",
        users.find_or_create_social(&github(&id(2), &email), None, false, false)
    )
    .expect("by email");
    counted!(
        "find_or_create_social (new account)",
        users.find_or_create_social(&github(&id(3), &new), None, false, true)
    )
    .expect("created");

    counted!("sessions::end_others", server::sessions::end_others(pool, sam.id, None)).expect("db");
    counts
}

/// Check out every connection the pool allows at once, so each is open (and has run its setup
/// statements) before anything is counted.
async fn open_every_connection(pool: &store::Pool) {
    macro_rules! open {
        ($p:expr) => {{
            let mut held = Vec::new();
            for _ in 0..$p.options().get_max_connections() {
                held.push($p.acquire().await.expect("connection"));
            }
        }};
    }
    match pool {
        store::Pool::Sqlite(p) => open!(p),
        store::Pool::Postgres(p) => open!(p),
    }
}

#[tokio::test]
async fn statements_per_user_store_method() {
    install_counter();
    let t = TestApp::new().await;
    let pool = t.app.pool.clone();
    // Opening a connection logs statements of its own: open them all first, and warm up with a
    // first pass; the second counts only the methods.
    open_every_connection(&pool).await;
    let counts = t.laravel.scope(async || (pass(&pool, 1).await, pass(&pool, 2).await).1).await;
    let postgres = pool.is_postgres();
    let mut over = Vec::new();
    for (name, n) in &counts {
        eprintln!("| `{name}` | {n} |");
        let expected = EXPECTED.iter().find(|(m, ..)| m == name).map(|&(_, s, p)| if postgres { p } else { s });
        if expected.is_some_and(|e| *n > e) {
            over.push(format!("{name}: {n} > {expected:?}"));
        }
    }
    assert!(over.is_empty(), "more statements than recorded: {over:?}");
}
