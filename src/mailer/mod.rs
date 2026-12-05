//! Outgoing mail, through Laravel for Rust's mailer. `[mail] url` picks the driver: `smtp://` or
//! `smtps://` (our [`Smtp`] transport, since Laravel has no SMTP), `log`, or `memory` (kept in
//! the app's [`Outbox`], for tests). `deliver` renders a `resources/mail/*.md` template and sends it.

mod template;

use std::sync::{Arc, Mutex, PoisonError};

use crate::config::ExposeSecret;
use laravel::{
    config::mail::MailerConfig,
    foundation::ApplicationBuilder,
    mail::{Email, Mailable, Message, SentMessage, Transport},
};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor, message::Mailbox, message::MultiPart};

pub use template::Template;

use crate::{config::Config, error::AppError};

/// `[mail]`.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailConfig {
    /// `smtp://user:pass@host:587?tls=required`, `smtps://…`, `log` or `memory`. May hold a password.
    pub url: crate::config::SecretString,
    /// The sender, `intf <noreply@intf.example>`.
    pub from: String,
    /// Must stay `false`: there is no queue worker yet. Accepted so older configs still load.
    #[serde(default)]
    pub queue: bool,
}

impl Default for MailConfig {
    fn default() -> Self {
        Self { url: "log".into(), from: "hello@example.test".into(), queue: false }
    }
}

/// Why mail couldn't be set up or rendered.
#[derive(Debug)]
pub enum Error {
    /// A `from` that is not an email address.
    Address(String),
    /// A URL no driver takes.
    Url(String),
    /// A template without a `Subject:` line, or a `{{name}}` with no value.
    Template(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address(a) => write!(f, "`{a}` is not an email address"),
            Self::Url(u) => write!(f, "mail url: {u}"),
            Self::Template(t) => write!(f, "mail template: {t}"),
        }
    }
}

impl std::error::Error for Error {}

/// A rendered mail for one address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// The recipient's address.
    pub to: String,
    /// The subject, values filled in.
    pub subject: String,
    /// The plain-text body. Every mail has one.
    pub text: String,
    /// The HTML alternative, which mail clients show instead.
    pub html: Option<String>,
}

impl Mailable for Rendered {
    fn build(&self) -> laravel::Result<Message> {
        let message = Message::new().subject(self.subject.clone()).text(self.text.clone());
        Ok(match &self.html {
            Some(html) => message.html(html.clone()),
            None => message,
        })
    }
}

/// The sender as Laravel's `MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME`.
pub fn from_env(cfg: &MailConfig) -> Result<Vec<(&'static str, String)>, Error> {
    let from: Mailbox = cfg.from.trim().parse().map_err(|_| Error::Address(cfg.from.clone()))?;
    let mut env = vec![("MAIL_FROM_ADDRESS", from.email.to_string())];
    if let Some(name) = from.name {
        env.push(("MAIL_FROM_NAME", name));
    }
    Ok(env)
}

/// Point Laravel's mail at `[mail] url`. A bad URL stops startup: falling back to the log
/// mailer would quietly write reset links into the logs.
pub fn configure(builder: ApplicationBuilder, cfg: &Config) -> Result<ApplicationBuilder, AppError> {
    let url = cfg.mail.url.expose_secret().trim().to_owned();
    if url == "log" && cfg.app.url.starts_with("https://") {
        tracing::warn!("[mail] url = \"log\" on an HTTPS deploy: mail (with its links) goes to the log, not to people");
    }
    let driver = match url.as_str() {
        "log" => "log",
        "memory" => "memory",
        u if u.starts_with("smtp://") || u.starts_with("smtps://") => "smtp",
        _ => return Err(AppError::Config(Error::Url("use smtp://..., smtps://..., log or memory".into()).to_string())),
    };
    let smtp = if driver == "smtp" {
        // The URL can hold a password: never echo it in the error.
        let built = AsyncSmtpTransport::<Tokio1Executor>::from_url(&url)
            .map_err(|e| AppError::Config(format!("mail url: not a valid SMTP URL ({e})")))?;
        Some(Smtp(built.build()))
    } else {
        None
    };
    Ok(builder
        .with_config(move |config, _| {
            config.mail.add_mailer("smtp", MailerConfig::custom("smtp"));
            config.mail.add_mailer("memory", MailerConfig::custom("memory"));
            config.mail.default = driver.to_owned();
        })
        .with_services(move |app| {
            app.instance(Outbox::default());
            app.mail()
                .extend("smtp", move |_, _| {
                    let smtp = smtp.clone();
                    async move { smtp.ok_or_else(|| laravel::Error::msg("[mail] url isn't an SMTP URL")) }
                })
                .extend("memory", async |app, _| Ok(Memory(app.resolve::<Outbox>().await?)));
        }))
}

/// Render `template` for `to` and send it now. A failure is logged and the caller carries on:
/// the person can ask again (a new link, a new reset).
pub async fn deliver(template: &str, to: &str, vars: &[(&str, &str)]) {
    if let Err(e) = send(template, to, vars).await {
        tracing::error!(error = %e, "sending mail");
    }
}

/// Render `template` for `to` and send it; the error says why it didn't go.
pub async fn send(template: &str, to: &str, vars: &[(&str, &str)]) -> Result<(), String> {
    let rendered = Template::parse(template).and_then(|t| t.message(to, vars)).map_err(|e| e.to_string())?;
    laravel::mail::to(to).send(rendered).await.map(drop).map_err(|e| e.to_string())
}

/// SMTP through lettre.
#[derive(Clone)]
struct Smtp(AsyncSmtpTransport<Tokio1Executor>);

fn mailbox(a: &laravel::mail::Address) -> laravel::Result<Mailbox> {
    let email =
        a.email().parse().map_err(|_| laravel::Error::msg(format!("`{}` is not an email address", a.email())))?;
    Ok(Mailbox::new(a.name().map(str::to_owned), email))
}

impl Transport for Smtp {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let mut builder = lettre::Message::builder().from(mailbox(email.from())?).subject(email.subject());
        for to in email.to() {
            builder = builder.to(mailbox(to)?);
        }
        let text = email.text().unwrap_or_default().to_owned();
        let mail = match email.html() {
            Some(html) => builder.multipart(MultiPart::alternative_plain_html(text, html.to_owned())),
            None => builder.body(text),
        }
        .map_err(|e| laravel::Error::msg(format!("building the mail: {e}")))?;
        self.0.send(mail).await.map_err(|e| laravel::Error::msg(format!("sending mail failed: {e}")))?;
        Ok(SentMessage::default())
    }
}

/// What the `memory` driver sent, oldest first. One per application.
#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Rendered>>>);

impl Outbox {
    /// Every mail sent so far.
    pub fn sent(&self) -> Vec<Rendered> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

struct Memory(Arc<Outbox>);

impl Transport for Memory {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let mut sent = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        for to in email.to() {
            sent.push(Rendered {
                to: to.email().to_owned(),
                subject: email.subject().to_owned(),
                text: email.text().unwrap_or_default().to_owned(),
                html: email.html().map(str::to_owned),
            });
        }
        Ok(SentMessage::default())
    }
}
