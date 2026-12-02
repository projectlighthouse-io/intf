//! Read-only: values the toolkit's `crypt` and `securecookie` crates wrote, keyed from the same
//! `APP_KEY`. New values are written in Laravel's formats; these readers stay for what's
//! already stored (TOTP secrets, alert channel settings) and for cookies still in browsers.
//!
//! Formats (toolkit at `db3cd6a`):
//! - `crypt`: `0x01` ‖ key id (4 bytes) ‖ nonce (24) ‖ XChaCha20-Poly1305 ciphertext and tag,
//!   with the purpose as associated data. Key id = HMAC-SHA256(key, "crypt/id")[..4], cipher
//!   key = HMAC-SHA256(key, "crypt/encrypt").
//! - `securecookie` signed: base64url(stamp ‖ HMAC-SHA256 tag), tag over
//!   u32-BE(len name) ‖ name ‖ stamp, MAC key = HMAC-SHA256(key, "securecookie/sign").
//! - `securecookie` encrypted: base64url(nonce (24) ‖ XChaCha20-Poly1305(stamp)), the cookie
//!   name as associated data, cipher key = HMAC-SHA256(key, "securecookie/encrypt").
//! - stamp = unix seconds (8 bytes, big-endian) ‖ JSON value.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hmac::{Hmac, Mac};
use serde::de::DeserializeOwned;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

const NONCE: usize = 24;
const TAG: usize = 32;
const STAMP: usize = 8;
/// Clock skew allowed for stamps from the future.
const SKEW: u64 = 60;

/// `APP_KEY`'s keys, newest first.
pub struct Keys(Vec<[u8; 32]>);

impl Keys {
    /// Comma-separated base64 keys, newest first, each with an optional `base64:` prefix.
    /// `None` if any isn't a 32-byte key.
    pub fn parse(s: &str) -> Option<Self> {
        let keys = s
            .split(',')
            .map(|k| STANDARD.decode(k.trim().trim_start_matches("base64:")).ok()?.try_into().ok())
            .collect::<Option<Vec<[u8; 32]>>>()?;
        (!keys.is_empty()).then_some(Self(keys))
    }

    /// Open a toolkit `crypt` value sealed for `purpose`.
    pub fn open(&self, purpose: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let header = 1 + 4 + NONCE;
        if sealed.len() < header || sealed[0] != 1 {
            return None;
        }
        let (id, nonce, body) = (&sealed[1..5], &sealed[5..header], &sealed[header..]);
        let key = self.0.iter().find(|k| derive(k, b"crypt/id")[..4] == *id)?;
        let aead = XChaCha20Poly1305::new(&derive(key, b"crypt/encrypt").into());
        aead.decrypt(XNonce::from_slice(nonce), Payload { msg: body, aad: purpose }).ok()
    }

    /// A toolkit `securecookie`-signed cookie value named `name`, no older than `max_age`.
    pub fn verify<T: DeserializeOwned>(&self, name: &str, value: &str, max_age: Duration) -> Option<T> {
        let raw = URL_SAFE_NO_PAD.decode(value).ok()?;
        if raw.len() < TAG + STAMP {
            return None;
        }
        let (stamped, tag) = raw.split_at(raw.len() - TAG);
        let signed = self.0.iter().any(|k| {
            let mut mac =
                <HmacSha256 as Mac>::new_from_slice(&derive(k, b"securecookie/sign")).expect("any key length");
            mac.update(&u32::try_from(name.len()).unwrap_or(u32::MAX).to_be_bytes());
            mac.update(name.as_bytes());
            mac.update(stamped);
            mac.verify_slice(tag).is_ok()
        });
        signed.then(|| unstamp(stamped, max_age)).flatten()
    }

    /// A toolkit `securecookie`-encrypted cookie value named `name`, no older than `max_age`.
    pub fn decrypt<T: DeserializeOwned>(&self, name: &str, value: &str, max_age: Duration) -> Option<T> {
        let raw = URL_SAFE_NO_PAD.decode(value).ok()?;
        if raw.len() < NONCE {
            return None;
        }
        let (nonce, ct) = raw.split_at(NONCE);
        let plain = self.0.iter().find_map(|k| {
            let aead = XChaCha20Poly1305::new(&derive(k, b"securecookie/encrypt").into());
            aead.decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: name.as_bytes() }).ok()
        })?;
        unstamp(&plain, max_age)
    }
}

/// The user signed in to a toolkit session row (`sessions.data`): the session crate's JSON,
/// with the auth crate's `_auth_id` in it. `None` for a guest or anything else.
pub fn session_user(data: &[u8]) -> Option<i64> {
    let stored: serde_json::Value = serde_json::from_slice(data).ok()?;
    stored.get("data")?.get("_auth_id")?.as_i64()
}

impl Keys {
    /// A toolkit remember-me cookie (`remember`, signed): the user id and the token to compare
    /// with `users.remember_token`.
    pub fn remember(&self, value: &str, max_age: Duration) -> Option<(i64, String)> {
        let (id, token): (serde_json::Value, String) = self.verify("remember", value, max_age)?;
        Some((id.as_i64()?, token))
    }
}

#[allow(clippy::expect_used, reason = "HMAC takes keys of any length")]
fn derive(key: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("any key length");
    m.update(label);
    m.finalize().into_bytes().into()
}

fn unstamp<T: DeserializeOwned>(raw: &[u8], max_age: Duration) -> Option<T> {
    let (ts, json) = raw.split_at_checked(STAMP)?;
    let ts = u64::from_be_bytes(ts.try_into().ok()?);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if ts > now + SKEW || now.saturating_sub(ts) > max_age.as_secs() {
        return None;
    }
    serde_json::from_slice(json).ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    //! Values written by the toolkit crates themselves, opened here.

    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);

    fn pair() -> (String, Keys) {
        let key = crypt::Keys::generate();
        let ours = Keys::parse(&key).unwrap();
        (key, ours)
    }

    #[test]
    fn opens_crypt_values_for_their_purpose_only() {
        let (key, ours) = pair();
        let toolkit = crypt::Encrypter::new(crypt::Keys::parse(&key).unwrap());
        let sealed = toolkit.encrypt(b"factor2/totp:7", b"twenty random bytes!").unwrap();
        assert_eq!(ours.open(b"factor2/totp:7", &sealed).as_deref(), Some(&b"twenty random bytes!"[..]));
        assert_eq!(ours.open(b"factor2/totp:8", &sealed), None, "another purpose");
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert_eq!(ours.open(b"factor2/totp:7", &tampered), None);
    }

    #[test]
    fn opens_values_sealed_with_an_older_key() {
        let old = crypt::Keys::generate();
        let sealed =
            crypt::Encrypter::new(crypt::Keys::parse(&old).unwrap()).encrypt(b"intf.alert_channel.v1", b"{}").unwrap();
        let rotated = Keys::parse(&format!("{}, base64:{old}", crypt::Keys::generate())).unwrap();
        assert_eq!(rotated.open(b"intf.alert_channel.v1", &sealed).as_deref(), Some(&b"{}"[..]));
        assert_eq!(Keys::parse(&crypt::Keys::generate()).unwrap().open(b"intf.alert_channel.v1", &sealed), None);
    }

    #[test]
    fn verifies_signed_cookies_for_their_name_only() {
        let (key, ours) = pair();
        let codec = securecookie::Codec::new(securecookie::Keys::parse(&key).unwrap());
        let value = codec.sign("two_factor_trusted", &(7_i64, "token")).unwrap();
        let back: Option<(i64, String)> = ours.verify("two_factor_trusted", &value, 30 * DAY);
        assert_eq!(back, Some((7, "token".to_owned())));
        assert_eq!(ours.verify::<(i64, String)>("remember", &value, 30 * DAY), None, "another cookie's name");
        assert_eq!(ours.verify::<(i64, String)>("two_factor_trusted", "forged", 30 * DAY), None);
    }

    #[test]
    fn decrypts_encrypted_cookies() {
        let (key, ours) = pair();
        let codec = securecookie::Codec::new(securecookie::Keys::parse(&key).unwrap());
        let value = codec.encrypt("intf_session", &"0193a1b2c3d4").unwrap();
        assert_eq!(ours.decrypt::<String>("intf_session", &value, DAY).as_deref(), Some("0193a1b2c3d4"));
        assert_eq!(ours.decrypt::<String>("session", &value, DAY), None);
    }

    #[test]
    fn finds_the_user_of_a_toolkit_session_row() {
        let signed_in = br#"{"data":{"_auth_id":42,"_token":"t"},"flash":[],"user_id":42}"#;
        assert_eq!(session_user(signed_in), Some(42));
        assert_eq!(session_user(br#"{"data":{"_token":"t"},"flash":[]}"#), None, "a guest");
        assert_eq!(session_user(b"{\"x\":1}"), None);
        assert_eq!(session_user(b"not json"), None);
    }

    #[test]
    fn reads_remember_cookies() {
        let (key, ours) = pair();
        let codec = securecookie::Codec::new(securecookie::Keys::parse(&key).unwrap());
        let value = codec.sign("remember", &(serde_json::json!(42), "tok")).unwrap();
        assert_eq!(ours.remember(&value, 400 * DAY), Some((42, "tok".to_owned())));
        let other = codec.sign("two_factor_trusted", &(serde_json::json!(42), "tok")).unwrap();
        assert_eq!(ours.remember(&other, 400 * DAY), None, "another cookie's value");
    }

    #[test]
    fn keys_must_be_32_bytes() {
        assert!(Keys::parse("bm90IDMyIGJ5dGVz").is_none());
        assert!(Keys::parse("").is_none());
    }
}
