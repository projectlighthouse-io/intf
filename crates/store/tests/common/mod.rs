//! A migrated database with one user and one team, for store tests.
#![allow(dead_code)] // each test file uses a different part

use std::{str::FromStr, time::Duration};

use domain::{
    ids::{TeamId, UserId},
    machines::{MachineKind, NewMachine},
    pools::{NewPool, PoolNetwork, PoolSettings},
    time::Timestamp,
    types::{Slug, WgPublicKey},
};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use store::SqliteStore;

/// A fixed "now" so tests don't depend on the clock.
pub const NOW: Timestamp = Timestamp(1_800_000_000);

pub struct Db {
    pub store: SqliteStore,
    pub pool: SqlitePool,
    pub user: UserId,
    pub team: TeamId,
    /// Removed on drop.
    file: Option<std::path::PathBuf>,
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Some(f) = &self.file {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", f.display()));
            }
        }
    }
}

/// In memory: one connection (each in-memory connection is its own database).
pub async fn memory() -> Db {
    open(SqliteConnectOptions::from_str("sqlite::memory:").expect("url"), 1, None).await
}

/// A temp file with several connections, for concurrency tests.
pub async fn file(name: &str) -> Db {
    let path = std::env::temp_dir().join(format!("intf-store-{name}-{}.db", std::process::id()));
    let opts = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(10));
    open(opts, 8, Some(path)).await
}

async fn open(opts: SqliteConnectOptions, max: u32, file: Option<std::path::PathBuf>) -> Db {
    let pool =
        SqlitePoolOptions::new().max_connections(max).connect_with(opts.foreign_keys(true)).await.expect("connect");
    sqlx::migrate!("../../migrations").run(&pool).await.expect("migrate");
    let user =
        sqlx::query_scalar("INSERT INTO users (uuid, name, email) VALUES ($1, 'Sam', 'sam@example.com') RETURNING id")
            .bind(uuid::Uuid::now_v7())
            .fetch_one(&pool)
            .await
            .map(UserId)
            .expect("user");
    let team = new_team(&pool).await;
    Db { store: SqliteStore::new(pool.clone()), pool, user, team, file }
}

/// Another team, with the default mesh range.
pub async fn new_team(pool: &SqlitePool) -> TeamId {
    sqlx::query_scalar("INSERT INTO teams (uuid, name) VALUES ($1, 'Lab') RETURNING id")
        .bind(uuid::Uuid::now_v7())
        .fetch_one(pool)
        .await
        .map(TeamId)
        .expect("team")
}

pub fn settings(name: &str) -> PoolSettings {
    PoolSettings {
        name: name.into(),
        slug: slug(name),
        description: Some("lab".into()),
        wg_port: domain::types::Port(51821),
        keepalive_secs: domain::types::Secs(15),
    }
}

pub fn slug(s: &str) -> Slug {
    s.parse().expect("slug")
}

pub fn new_pool(team: TeamId, name: &str) -> NewPool {
    NewPool {
        team_id: team,
        name: name.into(),
        slug: slug(name),
        description: None,
        network: PoolNetwork::Next { prefix_len: 24 },
    }
}

/// A distinct, valid WireGuard key per `n`.
pub fn key(n: u8) -> WgPublicKey {
    let mut s = format!("{n:0>42}");
    s.push_str("A=");
    s.parse().expect("key")
}

pub fn new_machine(pool: domain::ids::PoolId, name: &str, n: u8) -> NewMachine {
    NewMachine {
        pool_id: pool,
        name: slug(name),
        kind: MachineKind::Linux,
        wg_public_key: key(n),
        created_by: None,
        labels: vec![],
    }
}
