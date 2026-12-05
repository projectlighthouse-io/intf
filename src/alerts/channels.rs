//! What a channel needs to send (an address, a webhook URL, a signing secret), checked
//! when it's added and sealed with the app key at rest. The page only ever sees the
//! channel's `name`.

use domain::alerts::ChannelKind;
use reqwest::Url;
use serde::{Deserialize, Serialize};

/// Sealer purpose: a sealed channel config opens only as one.
pub const PURPOSE: &str = "intf.alert_channel.v1";

/// A channel's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChannelConfig {
    /// Mail to one address.
    Email {
        /// The address.
        to: String,
    },
    /// A Discord webhook URL.
    Discord {
        /// `https://discord.com/api/webhooks/…`.
        url: String,
    },
    /// A Slack incoming-webhook URL.
    Slack {
        /// `https://hooks.slack.com/services/…`.
        url: String,
    },
    /// An ntfy topic URL.
    Ntfy {
        /// e.g. `https://ntfy.sh/sam-homelab`.
        url: String,
        /// Access token for a protected topic.
        token: Option<String>,
    },
    /// Any URL; the JSON body is signed with HMAC-SHA256.
    Webhook {
        /// Where to POST.
        url: String,
        /// The signing key (hex). Shown once when the channel is made.
        secret: String,
    },
}

/// What the "Add a channel" form sends.
#[derive(Debug, Default, Deserialize)]
pub struct ChannelForm {
    /// Email address, for email.
    #[serde(default)]
    pub email: String,
    /// Webhook or topic URL, for the others.
    #[serde(default)]
    pub url: String,
    /// ntfy access token.
    #[serde(default)]
    pub token: String,
    /// What to call it, e.g. "#homelab". Optional.
    #[serde(default)]
    pub label: String,
}

/// Which form field is wrong, and why.
#[derive(Debug, PartialEq, Eq)]
pub struct FormError(pub &'static str, pub String);

fn url_of(raw: &str, https_hosts: &[&str], path: &str) -> Result<Url, FormError> {
    let bad = |m: &str| FormError("url", m.to_owned());
    let url = Url::parse(raw.trim()).map_err(|_| bad("That isn't a URL."))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("Leave credentials out of the URL."));
    }
    if https_hosts.is_empty() {
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(bad("Use an http:// or https:// URL."));
        }
        return Ok(url);
    }
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !https_hosts.contains(&host) || !url.path().starts_with(path) {
        return Err(bad(&format!("Paste the webhook URL: https://{}{path}…", https_hosts[0])));
    }
    Ok(url)
}

impl ChannelConfig {
    /// Check the form for `kind`. Returns the config and the name the page shows. A
    /// webhook gets a fresh signing secret from `secret`.
    ///
    /// # Errors
    /// The field that's wrong.
    pub fn from_form(
        kind: ChannelKind,
        form: &ChannelForm,
        secret: impl FnOnce() -> String,
    ) -> Result<(Self, String), FormError> {
        let label = form.label.trim();
        let named = |fallback: String| if label.is_empty() { fallback } else { label.chars().take(100).collect() };
        Ok(match kind {
            ChannelKind::Email => {
                let to = form.email.trim();
                let ok = to.len() <= 254
                    && to.split_once('@').is_some_and(|(a, d)| !a.is_empty() && d.contains('.') && !d.ends_with('.'))
                    && !to.contains(char::is_whitespace);
                if !ok {
                    return Err(FormError("email", "Enter an email address.".into()));
                }
                (Self::Email { to: to.to_owned() }, to.to_owned())
            }
            ChannelKind::Discord => {
                let url = url_of(&form.url, &["discord.com", "discordapp.com"], "/api/webhooks/")?;
                (Self::Discord { url: url.into() }, named("Discord webhook".into()))
            }
            ChannelKind::Slack => {
                let url = url_of(&form.url, &["hooks.slack.com"], "/services/")?;
                (Self::Slack { url: url.into() }, named("Slack webhook".into()))
            }
            ChannelKind::Ntfy => {
                let url = url_of(&form.url, &[], "")?;
                let name = format!("{}{}", url.host_str().unwrap_or_default(), url.path());
                let token = Some(form.token.trim().to_owned()).filter(|t| !t.is_empty());
                (Self::Ntfy { url: url.into(), token }, named(name))
            }
            ChannelKind::Webhook => {
                let url = url_of(&form.url, &[], "")?;
                let name = url.host_str().unwrap_or_default().to_owned();
                (Self::Webhook { url: url.into(), secret: secret() }, named(name))
            }
        })
    }

    /// Seal for the database.
    ///
    /// # Errors
    /// Encryption failed.
    pub fn seal(&self, sealer: &dyn identity::Sealer) -> Result<Vec<u8>, String> {
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        sealer.seal(PURPOSE, &json).map_err(|e| e.to_string())
    }

    /// Open what [`seal`](Self::seal) made.
    ///
    /// # Errors
    /// Wrong key (APP_KEY changed) or a damaged value.
    pub fn open(sealed: &[u8], sealer: &dyn identity::Sealer) -> Result<Self, String> {
        let json = sealer.open(PURPOSE, sealed).ok_or("can't open the channel's settings: was APP_KEY changed?")?;
        serde_json::from_slice(&json).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(url: &str) -> ChannelForm {
        ChannelForm { url: url.into(), ..ChannelForm::default() }
    }

    fn secret() -> String {
        "s3cret".into()
    }

    #[test]
    fn forms_are_checked_per_kind() {
        let email = ChannelForm { email: " sam@example.com ".into(), ..ChannelForm::default() };
        let (cfg, name) = ChannelConfig::from_form(ChannelKind::Email, &email, secret).expect("email");
        assert_eq!((cfg, name.as_str()), (ChannelConfig::Email { to: "sam@example.com".into() }, "sam@example.com"));
        let bad = ChannelForm { email: "sam".into(), ..ChannelForm::default() };
        assert_eq!(
            ChannelConfig::from_form(ChannelKind::Email, &bad, secret).map(drop).expect_err("bad email").0,
            "email"
        );

        let hook = "https://discord.com/api/webhooks/1/abc";
        assert!(ChannelConfig::from_form(ChannelKind::Discord, &form(hook), secret).is_ok());
        for bad in [
            "http://discord.com/api/webhooks/1/abc",
            "https://evil.example/api/webhooks/1",
            "https://discord.com/other",
        ] {
            assert!(ChannelConfig::from_form(ChannelKind::Discord, &form(bad), secret).is_err(), "{bad}");
        }
        assert!(ChannelConfig::from_form(ChannelKind::Webhook, &form("https://u:p@example.com/x"), secret).is_err());
        assert!(ChannelConfig::from_form(ChannelKind::Webhook, &form("ftp://example.com/x"), secret).is_err());

        let (cfg, name) = ChannelConfig::from_form(ChannelKind::Webhook, &form("https://hooks.example.com/in"), secret)
            .expect("webhook");
        assert_eq!(name, "hooks.example.com");
        assert!(matches!(cfg, ChannelConfig::Webhook { secret, .. } if secret == "s3cret"));
        let labelled = ChannelForm { label: "#homelab".into(), ..form(hook) };
        assert_eq!(ChannelConfig::from_form(ChannelKind::Discord, &labelled, secret).expect("ok").1, "#homelab");
    }

    #[test]
    fn sealed_configs_open_only_with_the_same_key() {
        let key = crypt::Keys::generate();
        let a = crate::sealer::AppSealer::from_app_key(&key).expect("keys");
        let b = crate::sealer::AppSealer::from_app_key(&crypt::Keys::generate()).expect("keys");
        let cfg = ChannelConfig::Ntfy { url: "https://ntfy.sh/t".into(), token: Some("tk".into()) };
        let sealed = cfg.seal(&a).expect("seal");
        assert!(!String::from_utf8_lossy(&sealed).contains("tk"), "the token isn't readable at rest");
        assert_eq!(ChannelConfig::open(&sealed, &a).expect("open"), cfg);
        assert!(ChannelConfig::open(&sealed, &b).is_err());

        // A config the toolkit sealed (before Laravel) still opens.
        let toolkit = crypt::Encrypter::new(crypt::Keys::parse(&key).expect("keys"));
        let old = toolkit.encrypt(PURPOSE.as_bytes(), &serde_json::to_vec(&cfg).expect("json")).expect("seal");
        assert_eq!(ChannelConfig::open(&old, &a).expect("open old"), cfg);
    }
}
