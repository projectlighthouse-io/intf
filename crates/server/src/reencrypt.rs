//! `intf secrets:reencrypt`: rewrite secrets still in the toolkit's encryption format
//! (alert channel settings) in Laravel's, so nothing depends on the old reader. A backup comes
//! first (SQLite: taken here; Postgres: yours, confirmed with `--backed-up`), and the rewrite
//! is one transaction: a value that doesn't open stops it and nothing changes.
//!
//! TOTP secrets join at the identity switch: until then the toolkit's two-factor crate reads
//! them, and it only reads its own format.

use identity::Sealer;
use store::{Pool, run};

use crate::{alerts::channels::PURPOSE as CHANNEL, error::AppError, state::App};

/// Whether a value is in the toolkit's format (`crypt`, version byte `0x01`).
fn is_legacy(sealed: &[u8]) -> bool {
    sealed.first() == Some(&1)
}

/// How the backup is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backup {
    /// Take one now (SQLite).
    Take,
    /// The operator took one (Postgres, or tests).
    AlreadyTaken,
}

/// Rewrite every toolkit-format secret. Returns how many were rewritten; 0 touches nothing,
/// not even the backup.
///
/// # Errors
/// No backup on Postgres, a failed backup, a value that doesn't open, or the database.
pub async fn run(app: &App, backup: Backup) -> Result<usize, AppError> {
    let rows: Vec<(i64, Vec<u8>)> =
        run!(&app.pool, |p| sqlx::query_as("SELECT id, config FROM alert_channels").fetch_all(p).await)?;
    let legacy: Vec<_> = rows.into_iter().filter(|(_, c)| is_legacy(c)).collect();
    if legacy.is_empty() {
        return Ok(0);
    }
    match (backup, &app.pool) {
        (Backup::Take, Pool::Sqlite(_)) => {
            let file = crate::backup::run(&app.pool, &app.cfg.backup).await?;
            tracing::info!(file = %file.display(), "backed up before re-encrypting");
        }
        (Backup::Take, Pool::Postgres(_)) => {
            return Err(AppError::Config(
                "take a backup (pg_dump or your provider's) first, then run `intf secrets:reencrypt --backed-up`"
                    .into(),
            ));
        }
        (Backup::AlreadyTaken, _) => {}
    }
    let mut resealed = Vec::with_capacity(legacy.len());
    for (id, sealed) in &legacy {
        let plain = app.sealer.open(CHANNEL, sealed).ok_or_else(|| {
            AppError::Config(format!("alert channel {id}: its settings don't open with APP_KEY; nothing changed"))
        })?;
        resealed.push((*id, app.sealer.seal(CHANNEL, &plain).map_err(|e| AppError::Config(e.to_string()))?));
    }
    run!(&app.pool, |p| {
        let mut tx = p.begin().await?;
        for (id, config) in &resealed {
            sqlx::query("UPDATE alert_channels SET config = $1 WHERE id = $2")
                .bind(config)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    })?;
    Ok(resealed.len())
}

#[cfg(test)]
mod tests {
    use super::is_legacy;

    #[test]
    fn tells_the_formats_apart() {
        assert!(is_legacy(&[1, 0, 0]));
        assert!(!is_legacy(b"eyJpdiI6"), "Laravel's payload is base64 JSON");
        assert!(!is_legacy(&[]));
    }
}
