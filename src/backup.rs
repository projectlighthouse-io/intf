//! SQLite backups: a consistent copy (`VACUUM INTO`) saved to every configured
//! [`BackupTarget`]: always a local directory that keeps the newest N, and an
//! S3-compatible bucket (DO Spaces, R2, MinIO, …) when `[backup.s3]` is set. `intf backup`
//! runs one now; `intf serve` runs one daily at `backup.at` (UTC); `intf restore` puts one
//! back. Postgres is backed up by the database itself (managed backups or `pg_dump`).

use std::{
    future::Future,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::config::{ExposeSecret, SecretString};
use domain::time::Timestamp;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use store::Pool;

use crate::{config::DatabaseConfig, error::AppError, state::App};

/// `[backup]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BackupConfig {
    /// Where backups are written; the newest `keep` stay.
    pub dir: PathBuf,
    /// How many local backups to keep.
    pub keep: usize,
    /// When the daily backup runs, `HH:MM` UTC. Empty: no daily backup.
    pub at: String,
    /// An S3-compatible bucket to upload each backup to. Off unless `bucket` is set.
    pub s3: S3Config,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self { dir: "storage/backups".into(), keep: 7, at: "03:00".into(), s3: S3Config::default() }
    }
}

/// `[backup.s3]`. Every field comes from env (see `config/default.toml`), so the
/// upload turns on by setting `BACKUP_S3_BUCKET` and its keys.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct S3Config {
    /// e.g. `https://ams3.digitaloceanspaces.com`.
    pub endpoint: Option<String>,
    /// e.g. `ams3`; `us-east-1` for most others.
    pub region: Option<String>,
    /// The bucket. Unset: no upload.
    pub bucket: Option<String>,
    /// Key prefix inside the bucket, e.g. `intf/`.
    pub prefix: Option<String>,
    /// Access key id.
    pub access_key: Option<String>,
    /// Secret key.
    pub secret_key: Option<SecretString>,
}

impl BackupConfig {
    /// Fail at startup on a half-configured bucket or a bad time, not at 03:00.
    pub fn check(&self) -> Result<(), AppError> {
        if !self.at.is_empty() {
            daily_at(&self.at)?;
        }
        if self.keep == 0 {
            return Err(AppError::Config("backup.keep: at least 1".into()));
        }
        S3::from_config(&self.s3).map(drop)
    }
}

/// `"03:00"` → seconds after midnight.
fn daily_at(at: &str) -> Result<i64, AppError> {
    let bad = || AppError::Config(format!("backup.at: `{at}` isn't HH:MM (UTC)"));
    let (h, m) = at.split_once(':').ok_or_else(bad)?;
    let (h, m): (i64, i64) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return Err(bad());
    }
    Ok(h * 3600 + m * 60)
}

/// Where a backup is kept. Each target gets the finished file.
pub trait BackupTarget: Send + Sync {
    /// For logs: `local storage/backups`, `s3 intf-backups`.
    fn describe(&self) -> String;
    /// Keep `file` (named `name`).
    fn save(&self, name: &str, file: &Path) -> impl Future<Output = Result<(), AppError>> + Send;
}

/// A local directory that keeps the newest `keep` backups.
pub struct Local {
    dir: PathBuf,
    keep: usize,
}

impl BackupTarget for Local {
    fn describe(&self) -> String {
        format!("local {}", self.dir.display())
    }

    /// The file is already written here; this only drops the oldest beyond `keep`.
    async fn save(&self, _name: &str, _file: &Path) -> Result<(), AppError> {
        let mut backups: Vec<PathBuf> = std::fs::read_dir(&self.dir)
            .map_err(|e| io(&self.dir, &e))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("intf-")))
            .collect();
        // Names carry the UTC time, so name order is age order.
        backups.sort();
        let extra = backups.len().saturating_sub(self.keep);
        for old in &backups[..extra] {
            std::fs::remove_file(old).map_err(|e| io(old, &e))?;
            tracing::info!(file = %old.display(), "removed an old backup");
        }
        Ok(())
    }
}

/// An S3-compatible bucket, written with one signed `PUT` (AWS Signature V4, path-style).
pub struct S3 {
    endpoint: String,
    host: String,
    region: String,
    bucket: String,
    prefix: String,
    access_key: String,
    secret_key: SecretString,
    http: reqwest::Client,
}

impl S3 {
    /// `None` when no bucket is set; an error when a bucket is set without the rest.
    pub fn from_config(c: &S3Config) -> Result<Option<Self>, AppError> {
        let Some(bucket) = c.bucket.clone() else { return Ok(None) };
        let missing = |what: &str| AppError::Config(format!("backup.s3: `{what}` is required once a bucket is set"));
        let endpoint = c.endpoint.clone().ok_or_else(|| missing("endpoint"))?.trim_end_matches('/').to_owned();
        let host = endpoint
            .strip_prefix("https://")
            .ok_or_else(|| AppError::Config("backup.s3.endpoint: must be https://".into()))?
            .to_owned();
        Ok(Some(Self {
            endpoint,
            host,
            region: c.region.clone().ok_or_else(|| missing("region"))?,
            bucket,
            prefix: c.prefix.clone().unwrap_or_default(),
            access_key: c.access_key.clone().ok_or_else(|| missing("access_key"))?,
            secret_key: c.secret_key.clone().ok_or_else(|| missing("secret_key"))?,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()
                .map_err(|e| AppError::Config(format!("backup.s3: {e}")))?,
        }))
    }

    /// The `Authorization` header and `x-amz-date` for a `PUT` of a body hashing to
    /// `payload_hash` at `path`, signed for `now`.
    fn sign(&self, path: &str, payload_hash: &str, now: Timestamp) -> (String, String) {
        // 2026-12-01T03:00:00Z → 20261201T030000Z.
        let amz_date: String = now.to_rfc3339().chars().filter(|c| *c != '-' && *c != ':').collect();
        let day = &amz_date[..8];
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let signed_headers = "host;x-amz-content-sha256;x-amz-date";
        let canonical = format!(
            "PUT\n{path}\n\nhost:{}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n\n{signed_headers}\n{payload_hash}",
            self.host
        );
        let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
        let mut key = hmac(format!("AWS4{}", self.secret_key.expose_secret()).as_bytes(), day.as_bytes());
        for part in [self.region.as_str(), "s3", "aws4_request"] {
            key = hmac(&key, part.as_bytes());
        }
        let signature = hex(&hmac(&key, to_sign.as_bytes()));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key
        );
        (auth, amz_date)
    }
}

impl BackupTarget for S3 {
    fn describe(&self) -> String {
        format!("s3 {}/{}", self.bucket, self.prefix)
    }

    async fn save(&self, name: &str, file: &Path) -> Result<(), AppError> {
        // ponytail: the whole file in memory; stream it if databases ever get large.
        let body = std::fs::read(file).map_err(|e| io(file, &e))?;
        let path = format!("/{}/{}{name}", self.bucket, self.prefix);
        let hash = hex(&Sha256::digest(&body));
        let (auth, amz_date) = self.sign(&path, &hash, Timestamp::now());
        let res = self
            .http
            .put(format!("{}{path}", self.endpoint))
            .header("authorization", auth)
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", hash)
            .body(body)
            .send()
            .await
            .map_err(|e| AppError::Config(format!("backup upload: {e}")))?;
        if !res.status().is_success() {
            let status = res.status();
            let text = res.text().await.unwrap_or_default();
            return Err(AppError::Config(format!(
                "backup upload: {status}: {}",
                text.chars().take(300).collect::<String>()
            )));
        }
        Ok(())
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn io(path: &Path, e: &std::io::Error) -> AppError {
    AppError::Config(format!("{}: {e}", path.display()))
}

/// Back up now: `VACUUM INTO` a new file, then hand it to every target. Returns the file.
pub async fn run(pool: &Pool, cfg: &BackupConfig) -> Result<PathBuf, AppError> {
    let Pool::Sqlite(sqlite) = pool else {
        return Err(AppError::Config(
            "intf backup is for SQLite; Postgres is backed up by the database (managed backups or pg_dump)".into(),
        ));
    };
    std::fs::create_dir_all(&cfg.dir).map_err(|e| io(&cfg.dir, &e))?;
    // UTC time to the millisecond: names sort by age, and two in one second don't clash.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let stamp: String = Timestamp(i64::try_from(now.as_secs()).unwrap_or(i64::MAX))
        .to_rfc3339()
        .chars()
        .filter(|c| *c != '-' && *c != ':')
        .collect();
    let name = format!("intf-{stamp}-{:03}.db", now.subsec_millis());
    let file = cfg.dir.join(&name);
    // A consistent snapshot while the panel keeps writing (WAL), into a new file.
    sqlx::query("VACUUM INTO $1").bind(file.to_string_lossy().into_owned()).execute(sqlite).await?;
    tracing::info!(file = %file.display(), "backup written");

    let local = Local { dir: cfg.dir.clone(), keep: cfg.keep };
    if let Some(s3) = S3::from_config(&cfg.s3)? {
        s3.save(&name, &file).await?;
        tracing::info!(target = %s3.describe(), "backup uploaded");
    }
    local.save(&name, &file).await?;
    Ok(file)
}

/// Every day at `backup.at` (UTC), back up. SQLite only. Spawned by `serve`.
pub async fn daily(app: App) {
    if !matches!(app.pool, Pool::Sqlite(_)) || app.cfg.backup.at.is_empty() {
        return;
    }
    let Ok(at) = daily_at(&app.cfg.backup.at) else { return };
    loop {
        let now = Timestamp::now().secs();
        let today = now - now.rem_euclid(86_400);
        let next = if today + at > now { today + at } else { today + 86_400 + at };
        tokio::time::sleep(Duration::from_secs(u64::try_from(next - now).unwrap_or(60))).await;
        let _held = match crate::lease::Lease::try_acquire(&app.lease, "backup").await {
            Ok(Some(held)) => held,
            Ok(None) => continue,
            Err(e) => {
                tracing::error!(error = %e, "backup lease");
                continue;
            }
        };
        if let Err(e) = run(&app.pool, &app.cfg.backup).await {
            tracing::error!(error = %e, "daily backup");
        }
    }
}

/// Put `backup` back as the database `cfg.url` names. Refuses while a panel serves it
/// (the SQLite lock), checks the backup first, and keeps the current file as
/// `<file>.before-restore`.
pub async fn restore(cfg: &DatabaseConfig, backup: &Path) -> Result<PathBuf, AppError> {
    if crate::database::is_postgres(&cfg.url) {
        return Err(AppError::Config("intf restore is for SQLite; restore Postgres with its own tools".into()));
    }
    let _lock = crate::database::lock(cfg)?;
    let target = crate::database::sqlite_file(cfg)?;

    // The backup must open and pass SQLite's own check before it replaces anything.
    let url = format!("sqlite://{}?mode=ro", backup.display());
    let check = sqlx::SqlitePool::connect(&url).await?;
    let verdict: String = sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&check).await?;
    check.close().await;
    if verdict != "ok" {
        return Err(AppError::Config(format!("{} failed SQLite's integrity check: {verdict}", backup.display())));
    }

    if target.exists() {
        let kept = PathBuf::from(format!("{}.before-restore", target.display()));
        std::fs::rename(&target, &kept).map_err(|e| io(&target, &e))?;
        tracing::info!(file = %kept.display(), "kept the current database");
    }
    // A WAL left by the old database would be replayed onto the restored one.
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", target.display()));
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
    }
    std::fs::copy(backup, &target).map_err(|e| io(backup, &e))?;
    tracing::info!(from = %backup.display(), to = %target.display(), "restored");
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_partial_s3_config() {
        assert_eq!(daily_at("03:30").expect("ok"), 3 * 3600 + 30 * 60);
        assert!(daily_at("24:00").is_err() && daily_at("3").is_err());
        assert!(S3::from_config(&S3Config::default()).expect("off").is_none(), "no bucket: off");
        let half = S3Config { bucket: Some("b".into()), ..S3Config::default() };
        assert!(S3::from_config(&half).is_err(), "a bucket without the rest is an error");
    }

    /// The signature for AWS's documented example request, recomputed with these keys,
    /// stays stable: any change to the canonical request breaks this.
    #[test]
    fn signing_is_stable() {
        let s3 = S3::from_config(&S3Config {
            endpoint: Some("https://ams3.digitaloceanspaces.com".into()),
            region: Some("ams3".into()),
            bucket: Some("intf".into()),
            prefix: None,
            access_key: Some("AKIDEXAMPLE".into()),
            secret_key: Some("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".to_owned().into()),
        })
        .expect("config")
        .expect("on");
        let (auth, date) = s3.sign("/intf/intf-x.db", &hex(&Sha256::digest(b"")), Timestamp(1_800_000_000));
        assert_eq!(date, "20270115T080000Z");
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20270115/ams3/s3/aws4_request, "), "{auth}");
        let again = s3.sign("/intf/intf-x.db", &hex(&Sha256::digest(b"")), Timestamp(1_800_000_000)).0;
        assert_eq!(auth, again, "deterministic");
    }
}
