//! `intf secrets:reencrypt`: rewrite secrets still in the toolkit's encryption format (alert
//! channel settings, TOTP secrets) in Laravel's, so nothing depends on the old reader. A backup
//! comes first (SQLite: taken here; Postgres: yours, confirmed with `--backed-up`), and the
//! rewrite is one transaction: a value that doesn't open stops it and nothing changes.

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
    let channels: Vec<(i64, Vec<u8>)> =
        run!(&app.pool, |p| sqlx::query_as("SELECT id, config FROM alert_channels").fetch_all(p).await)?;
    let totp: Vec<(i64, Vec<u8>)> =
        run!(&app.pool, |p| sqlx::query_as("SELECT user_id, secret_encrypted FROM totp_secrets").fetch_all(p).await)?;
    let channels: Vec<_> = channels.into_iter().filter(|(_, c)| is_legacy(c)).collect();
    let totp: Vec<_> = totp.into_iter().filter(|(_, s)| is_legacy(s)).collect();
    if channels.is_empty() && totp.is_empty() {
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
    let reseal = |purpose: &str, sealed: &[u8], what: String| {
        let plain = app
            .sealer
            .open(purpose, sealed)
            .ok_or_else(|| AppError::Config(format!("{what}: it doesn't open with APP_KEY; nothing changed")))?;
        app.sealer.seal(purpose, &plain).map_err(|e| AppError::Config(e.to_string()))
    };
    let mut new_channels = Vec::with_capacity(channels.len());
    for (id, sealed) in &channels {
        new_channels.push((*id, reseal(CHANNEL, sealed, format!("alert channel {id}: its settings"))?));
    }
    let mut new_totp = Vec::with_capacity(totp.len());
    for (user, sealed) in &totp {
        new_totp.push((*user, reseal(&totp_purpose(*user), sealed, format!("user {user}: their TOTP secret"))?));
    }
    run!(&app.pool, |p| {
        let mut tx = p.begin().await?;
        for (id, config) in &new_channels {
            sqlx::query("UPDATE alert_channels SET config = $1 WHERE id = $2")
                .bind(config)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for (user, secret) in &new_totp {
            sqlx::query("UPDATE totp_secrets SET secret_encrypted = $1 WHERE user_id = $2")
                .bind(secret)
                .bind(user)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    })?;
    Ok(new_channels.len() + new_totp.len())
}

/// What a user's TOTP secret is sealed for (the toolkit's purpose, kept by
/// `identity::two_factor`).
fn totp_purpose(user: i64) -> String {
    format!("factor2/totp:{user}")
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
