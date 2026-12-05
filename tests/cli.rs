//! The binary's startup checks, run as a process from the workspace root.

use std::process::{Command, Output};

fn intf(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_intf"));
    // `config/` lives at the root, beside this package.
    cmd.current_dir(env!("CARGO_MANIFEST_DIR")).args(args);
    // Start from a clean slate so a developer's .env or shell does not leak in.
    for var in [
        "APP_ENV",
        "APP_KEY",
        "APP_PREVIOUS_KEYS",
        "DATABASE_URL",
        "MAIL_URL",
        "MAIL_FROM",
        "MAIL_FROM_ADDRESS",
        "MAIL_FROM_NAME",
        "RUST_LOG",
        "LOG_LEVEL",
        "LOG_FORMAT",
        "INTF_ADDR",
        "SERVER_HOST",
        "SERVER_PORT",
        "PORT",
        "SESSION_LIFETIME",
        "SESSION_COOKIE",
        "SESSION_SAME_SITE",
        "SESSION_SECURE_COOKIE",
        "DB_MAX_CONNECTIONS",
    ] {
        cmd.env_remove(var);
    }
    cmd.env("DATABASE_URL", "sqlite::memory:").envs(env.iter().copied());
    cmd.output().expect("run intf")
}

#[test]
fn missing_app_key_stops_startup() {
    // An empty value counts as unset, and beats a value from .env.
    let out = intf(&["config:show"], &[("APP_KEY", "")]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("APP_KEY is not set"));
}

#[test]
fn malformed_app_key_stops_startup_without_echoing_it() {
    let out = intf(&["config:show"], &[("APP_KEY", "not-base64!!")]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("crypt.app_key"));
    assert!(!stderr.contains("not-base64!!"));
}

#[test]
fn config_show_redacts_secrets() {
    let key = crypt::Keys::generate();
    let out = intf(&["config:show"], &[("APP_KEY", &key)]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("rate_limits.login.by"));
    assert!(stdout.contains("<redacted>"));
    assert!(!stdout.contains(&key));
}
