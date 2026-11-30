//! Outgoing mail: the mailer chosen by `[mail] url`, and `deliver` to render a
//! `resources/mail/*.md` template and send it.

use std::sync::Arc;

use configured::ExposeSecret;

use crate::{config::Config, error::AppError, state::App};

/// Build the mailer from config. A bad URL stops startup: falling back to the log
/// mailer would quietly write reset links into the logs.
pub fn from_config(cfg: &Config) -> Result<Arc<dyn mail::Mailer>, AppError> {
    let mailer = mail::from_config(&cfg.mail).map_err(|e| AppError::Config(format!("mail: {e}")))?;
    if cfg.mail.url.expose_secret().trim() == "log" && cfg.app.url.starts_with("https://") {
        tracing::warn!("[mail] url = \"log\" on an HTTPS deploy: mail (with its links) goes to the log, not to people");
    }
    Ok(Arc::from(mailer))
}

/// Render `template` for `to` and send it now. A failure is logged and the caller
/// carries on: the person can ask again (a new link, a new reset).
pub async fn deliver(app: &App, template: &str, to: &str, vars: &[(&str, &str)]) {
    let message = match mail::Template::parse(template).and_then(|t| t.message(to, vars)) {
        Ok(m) => m,
        Err(e) => return tracing::error!(error = %e, "mail template"),
    };
    if let Err(e) = app.mailer.send(message).await {
        tracing::error!(error = %e, "sending mail");
    }
}
