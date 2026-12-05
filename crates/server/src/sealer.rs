//! How stored secrets are encrypted ([`identity::Sealer`]): new values with Laravel's
//! encrypter (AES-256-CBC with HMAC-SHA256, keyed from `APP_KEY`, newest key first), with the
//! purpose sealed inside so a value can't be moved to another use; values the toolkit wrote
//! (`0x01` first byte) still open through [`identity::legacy`].

use crate::config::ExposeSecret;
use base64::{Engine, engine::general_purpose::STANDARD};
use laravel::crypt::{Cipher, Encrypter};
use serde::{Deserialize, Serialize};

use crate::{config::Config, error::AppError};

/// `APP_KEY`'s keys, in Laravel's format and the toolkit's.
pub struct AppSealer {
    /// Newest first: the first seals, any opens.
    keys: Vec<Encrypter>,
    legacy: identity::legacy::Keys,
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    purpose: String,
    /// Base64 of the plain bytes.
    value: String,
}

impl AppSealer {
    /// From `[crypt] app_key`.
    ///
    /// # Errors
    /// A key that isn't 32 bytes of base64 (checked at config load already).
    pub fn new(cfg: &Config) -> Result<Self, AppError> {
        Self::from_app_key(cfg.crypt.app_key.expose_secret())
    }

    /// From an `APP_KEY` value: comma-separated base64 keys, newest first.
    ///
    /// # Errors
    /// A key that isn't 32 bytes of base64.
    pub fn from_app_key(raw: &str) -> Result<Self, AppError> {
        let bad = || AppError::Config("crypt.app_key: not a list of base64 32-byte keys".into());
        let legacy = identity::legacy::Keys::parse(raw).ok_or_else(bad)?;
        let keys = raw
            .split(',')
            .map(|k| {
                let bytes = STANDARD.decode(k.trim().trim_start_matches("base64:")).map_err(|_| bad())?;
                Encrypter::new(bytes, Cipher::Aes256Cbc).map_err(|_| bad())
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { keys, legacy })
    }
}

impl identity::Sealer for AppSealer {
    fn seal(&self, purpose: &str, plain: &[u8]) -> Result<Vec<u8>, identity::Error> {
        let sealed = Sealed { purpose: purpose.to_owned(), value: STANDARD.encode(plain) };
        let newest = self.keys.first().ok_or(identity::Error::Crypto)?;
        Ok(newest.encrypt(sealed).map_err(|_| identity::Error::Crypto)?.into_bytes())
    }

    fn open(&self, purpose: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.first() == Some(&1) {
            return self.legacy.open(purpose.as_bytes(), sealed);
        }
        let payload = std::str::from_utf8(sealed).ok()?;
        let opened: Sealed = self.keys.iter().find_map(|k| k.decrypt(payload).ok())?;
        (opened.purpose == purpose).then(|| STANDARD.decode(opened.value).ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use identity::Sealer;

    use super::*;

    fn sealer(app_key: &str) -> AppSealer {
        AppSealer::from_app_key(app_key).unwrap()
    }

    #[test]
    fn seals_for_one_purpose_and_rotates() {
        let old = crypt::Keys::generate();
        let s = sealer(&old);
        let sealed = s.seal("factor2/totp:7", b"secret").unwrap();
        assert_ne!(sealed.first(), Some(&1), "Laravel's format, not the toolkit's");
        assert_eq!(s.open("factor2/totp:7", &sealed).as_deref(), Some(&b"secret"[..]));
        assert_eq!(s.open("factor2/totp:8", &sealed), None, "another purpose");

        let rotated = sealer(&format!("{},{old}", crypt::Keys::generate()));
        assert_eq!(rotated.open("factor2/totp:7", &sealed).as_deref(), Some(&b"secret"[..]), "an older key opens");
        assert_eq!(sealer(&crypt::Keys::generate()).open("factor2/totp:7", &sealed), None, "an unknown key doesn't");
    }

    #[test]
    fn opens_what_the_toolkit_sealed() {
        let key = crypt::Keys::generate();
        let toolkit = crypt::Encrypter::new(crypt::Keys::parse(&key).unwrap());
        let sealed = toolkit.encrypt(b"intf.alert_channel.v1", br#"{"kind":"email"}"#).unwrap();
        let s = sealer(&key);
        assert_eq!(s.open("intf.alert_channel.v1", &sealed).as_deref(), Some(&br#"{"kind":"email"}"#[..]));
        assert_eq!(s.open("factor2/totp:1", &sealed), None);
    }
}
