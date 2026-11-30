//! Curve25519 keys, base64 like `wg` writes them.

use base64::{Engine, engine::general_purpose::STANDARD};
use x25519_dalek::StaticSecret;

/// A private key. Never printed or logged; written only to the agent's state file (0600).
#[derive(Clone)]
pub struct PrivateKey(StaticSecret);

/// A public key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PublicKey([u8; 32]);

/// A key that isn't 32 bytes of base64.
#[derive(Debug, thiserror::Error)]
#[error("not a WireGuard key: 32 bytes, base64")]
pub struct KeyError;

impl PrivateKey {
    /// A new random key from the OS RNG.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self(StaticSecret::from(bytes)))
    }

    /// Its public key.
    pub fn public(&self) -> PublicKey {
        PublicKey(x25519_dalek::PublicKey::from(&self.0).to_bytes())
    }

    /// Base64, for the state file and `wg`.
    pub fn to_base64(&self) -> String {
        STANDARD.encode(self.0.to_bytes())
    }

    /// From base64.
    pub fn from_base64(s: &str) -> Result<Self, KeyError> {
        decode(s).map(|b| Self(StaticSecret::from(b)))
    }
}

impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrivateKey(…)")
    }
}

impl PublicKey {
    /// Base64.
    pub fn to_base64(&self) -> String {
        STANDARD.encode(self.0)
    }

    /// From base64.
    pub fn from_base64(s: &str) -> Result<Self, KeyError> {
        decode(s).map(Self)
    }
}

impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PublicKey({})", self.to_base64())
    }
}

fn decode(s: &str) -> Result<[u8; 32], KeyError> {
    STANDARD.decode(s.trim()).ok().and_then(|v| v.try_into().ok()).ok_or(KeyError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_match_wg() {
        let key = PrivateKey::generate().expect("rng");
        let again = PrivateKey::from_base64(&key.to_base64()).expect("parse");
        assert_eq!(again.public(), key.public());
        assert_eq!(key.public().to_base64().len(), 44);
        assert!(format!("{key:?}").contains('…'), "never prints the key");

        // RFC 7748 test vector: what `wg pubkey` prints for this private key.
        let alice = PrivateKey::from_base64("dwdtCnMYpX08FsFyUbJmRd9ML4frwJkqsXf7pR25LCo=").expect("key");
        assert_eq!(alice.public().to_base64(), "hSDwCYkwp1R0i33ctD73Wg2/Og0mOBr066SpjqqbTmo=");
        assert!(PublicKey::from_base64("short").is_err());
    }
}
