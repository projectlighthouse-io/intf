//! The Laravel for Rust application around intf: the env it's given, where tasks may start,
//! and what linking it does to JSON.

mod common;

use server::config::LogFormat;

fn get(env: &laravel::config::Env, key: &str) -> Option<String> {
    env.get::<String>(key)
}

#[test]
fn laravel_env_maps_every_key_from_our_config() {
    let mut cfg = common::config();
    cfg.app.name = "lab".into();
    cfg.app.url = "https://intf.example".into();
    cfg.logging.filter = "info,server=debug".into();
    let (new, old) = ("bmV3bmV3bmV3bmV3bmV3bmV3bmV3bmV3bmV3bmV3bmU=", "b2xkb2xkb2xkb2xkb2xkb2xkb2xkb2xkb2xkb2xkb2w=");
    cfg.crypt.app_key = format!("{new}, base64:{old}").into();

    let env = server::config::laravel_env(&cfg);
    assert_eq!(get(&env, "APP_NAME").as_deref(), Some("lab"));
    assert_eq!(get(&env, "APP_URL").as_deref(), Some("https://intf.example"));
    assert_eq!(get(&env, "APP_DEBUG").as_deref(), Some("false"));
    // Newest first is ours; Laravel takes one key, the rest as previous keys, each `base64:`.
    assert_eq!(get(&env, "APP_KEY"), Some(format!("base64:{new}")));
    assert_eq!(get(&env, "APP_PREVIOUS_KEYS"), Some(format!("base64:{old}")));
    assert_eq!(get(&env, "RUST_LOG").as_deref(), Some("info,server=debug"));
    assert_eq!(get(&env, "LOG_FORMAT").as_deref(), Some("text"), "our `pretty` is Laravel's `text`");

    cfg.logging.format = LogFormat::Json;
    cfg.crypt.app_key = new.to_owned().into();
    let env = server::config::laravel_env(&cfg);
    assert_eq!(get(&env, "LOG_FORMAT").as_deref(), Some("json"));
    assert_eq!(get(&env, "APP_PREVIOUS_KEYS"), None, "one key: no previous keys");
    // The database goes over in code (`database::laravel_connection`), never as env.
    assert_eq!(get(&env, "DATABASE_URL"), None);
}

/// A task started with `tokio::spawn` runs outside Laravel, where its helpers (database,
/// mail, config) panic. `laravel::task::spawn` keeps the caller's context. The ones below
/// may stay: each is a connection or a request, which Laravel's router gives its own context.
const SPAWN_ALLOWED: &[&str] = &[
    // One task per HTTP connection; each request on it gets its context from the router.
    "src/serve.rs",
];

#[test]
fn background_tasks_start_inside_laravel() {
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut found = Vec::new();
    let mut dirs = vec![std::path::PathBuf::from(src)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read file");
            let rel =
                path.strip_prefix(env!("CARGO_MANIFEST_DIR")).expect("under crate").to_string_lossy().into_owned();
            for (i, line) in text.lines().enumerate() {
                if (line.contains("tokio::spawn(") || line.contains("tokio::task::spawn("))
                    && !SPAWN_ALLOWED.contains(&rel.as_str())
                {
                    found.push(format!("{rel}:{}: {}", i + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "use laravel::task::spawn, or add the file to SPAWN_ALLOWED with why:\n{}",
        found.join("\n")
    );
}

/// Laravel turns on serde_json's `arbitrary_precision`, and with it a float inside a tagged
/// enum can't be read from text (sqlx's `Json<T>` decodes from bytes, the same path). See
/// docs/json.md. When this starts failing, the restriction is gone: delete the doc and this.
#[tokio::test]
async fn floats_in_tagged_enums_dont_read_back_from_a_json_column() {
    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    #[serde(tag = "kind")]
    enum Reading {
        Temp { celsius: f64 },
    }

    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.expect("sqlite");
    let written = Reading::Temp { celsius: 21.5 };
    let back: Result<(sqlx::types::Json<Reading>,), _> =
        sqlx::query_as("SELECT $1 AS v").bind(sqlx::types::Json(&written)).fetch_one(&pool).await;
    let err = back.expect_err("arbitrary_precision is on, so this can't read back");
    assert!(err.to_string().contains("expected f64"), "{err}");

    // Integers are fine, and going through `serde_json::Value` reads floats too.
    let value: serde_json::Value = serde_json::to_value(&written).expect("to value");
    assert_eq!(serde_json::from_value::<Reading>(value).expect("from value"), written);
}

/// Passwords hashed by the toolkit (argon2id, any parameters) still match, and ask to be
/// rehashed; Laravel's bcrypt matches without asking.
#[tokio::test]
async fn toolkit_and_laravel_password_hashes_both_check() {
    use argon2::{Algorithm, Argon2, Params, PasswordHasher, Version, password_hash::SaltString};
    use server::passwords::{Check, check};
    let t = common::TestApp::new().await;
    let salt = SaltString::encode_b64(b"intf-test-salt16").expect("salt");
    let today = Argon2::default().hash_password(b"correct horse", &salt).expect("hash").to_string();
    let weak = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(8192, 1, 1, None).expect("params"))
        .hash_password(b"correct horse", &salt)
        .expect("hash")
        .to_string();
    t.laravel
        .scope(async || {
            for old in [&today, &weak] {
                assert_eq!(check("correct horse", old).await, Check::Match { rehash: true });
                assert_eq!(check("wrong horse", old).await, Check::NoMatch);
            }
            let bcrypt = laravel::hash::make("correct horse").await.expect("bcrypt");
            assert_eq!(check("correct horse", bcrypt.as_str()).await, Check::Match { rehash: false });
            assert_eq!(check("wrong horse", bcrypt.as_str()).await, Check::NoMatch);
            assert_eq!(check("x", "not a hash").await, Check::NoMatch);
        })
        .await;
}
