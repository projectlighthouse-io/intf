//! The backup drill: back up a SQLite database, restore it somewhere else, and find the
//! data there. Also: only `keep` copies stay, and a served database can't be restored over.

use std::time::Duration;

use intf::{
    backup::{self, BackupConfig},
    config::DatabaseConfig,
    database,
};

fn db(dir: &std::path::Path, name: &str) -> DatabaseConfig {
    DatabaseConfig {
        url: format!("sqlite://{}", dir.join(name).display()),
        busy_timeout: Duration::from_secs(1),
        pool: intf::config::PoolConfig::default(),
    }
}

async fn teams(cfg: &DatabaseConfig) -> Vec<String> {
    let pool = database::connect(cfg).await.expect("connect");
    let names = store::run!(&pool, |p| sqlx::query_scalar("SELECT name FROM teams ORDER BY id").fetch_all(p).await)
        .expect("teams");
    pool.close().await;
    names
}

/// The database `cfg` names, migrated as `intf migrate` does it: in a Laravel application whose
/// default connection it is (Laravel's migrator runs there).
async fn migrated(cfg: &DatabaseConfig) -> store::Pool {
    let (name, connection) = database::laravel_connection(cfg).expect("connection");
    let app = laravel::Application::configure()
        .replace_env(laravel::config::Env::from_iter([("APP_ENV", "testing")]))
        .with_config(move |config, _| {
            config.database.default = name.to_owned();
            config.database.add_connection(name, connection);
        })
        .create();
    app.scope(async || {
        let pool = database::pool(cfg).await.expect("pool");
        database::migrate(&pool).await.expect("migrate");
        pool
    })
    .await
}

#[tokio::test]
async fn back_up_restore_and_keep_n() {
    let dir = std::env::temp_dir().join(format!("intf-backup-drill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let live = db(&dir, "live.db");
    let pool = migrated(&live).await;
    store::run!(&pool, |p| {
        sqlx::query("INSERT INTO teams (uuid, name) VALUES ($1, 'Sam''s lab')")
            .bind(domain::ids::TeamUuid::new())
            .execute(p)
            .await
            .map(drop)
    })
    .expect("a team");

    let cfg = BackupConfig { dir: dir.join("backups"), keep: 2, ..BackupConfig::default() };
    let first = backup::run(&pool, &cfg).await.expect("backup");
    backup::run(&pool, &cfg).await.expect("again");
    backup::run(&pool, &cfg).await.expect("and again");
    let kept = std::fs::read_dir(&cfg.dir).expect("dir").count();
    assert_eq!(kept, 2, "only the newest `keep` stay");
    assert!(!first.exists(), "the oldest went");
    pool.close().await;

    // Restore the newest into a fresh place: the data is there.
    let newest = std::fs::read_dir(&cfg.dir).expect("dir").flatten().map(|e| e.path()).max().expect("a backup");
    let fresh = db(&dir, "restored/intf.db");
    backup::restore(&fresh, &newest).await.expect("restore");
    assert_eq!(teams(&fresh).await, ["Sam's lab"]);

    // While a panel serves the database, restore refuses.
    let held = database::lock(&fresh).expect("lock");
    let err = backup::restore(&fresh, &newest).await.expect_err("refused").to_string();
    assert!(err.contains("another intf is already serving"), "{err}");
    drop(held);

    // A file that isn't a database is refused before anything is replaced.
    let junk = dir.join("junk.db");
    std::fs::write(&junk, b"not sqlite").expect("junk");
    assert!(backup::restore(&fresh, &junk).await.is_err());
    assert_eq!(teams(&fresh).await, ["Sam's lab"], "untouched");

    std::fs::remove_dir_all(dir).expect("cleanup");
}
