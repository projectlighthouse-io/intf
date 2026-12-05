//! Secrets handed to people once (join tokens): random, recognisable by a prefix, stored
//! only as a SHA-256 hash.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::types::{TokenHash, TokenPrefix};
use sha2::{Digest, Sha256};

/// How much of a secret is kept in the clear to tell tokens apart: `join_` plus 4.
const PREFIX_LEN: usize = 9;

/// A secret just made: show `secret` once, store `prefix` and `hash`.
pub struct NewSecret {
    /// What the person copies, e.g. `join_r8Vn…`.
    pub secret: String,
    /// The visible start.
    pub prefix: TokenPrefix,
    /// SHA-256 of `secret`.
    pub hash: TokenHash,
}

/// A join token: `join_` and 256 random bits.
pub fn join_token() -> Result<NewSecret, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let secret = format!("join_{}", URL_SAFE_NO_PAD.encode(bytes));
    Ok(NewSecret { prefix: TokenPrefix(secret[..PREFIX_LEN].to_owned()), hash: hash(&secret), secret })
}

/// A webhook channel's signing key: `whsec_` and 256 random bits. Kept sealed (it's needed
/// to sign), shown once.
pub fn webhook_secret() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(format!("whsec_{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// A machine's agent credential: `intf_agent_` and 256 random bits. Only its hash is kept.
pub fn agent_credential() -> Result<(String, TokenHash), getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let secret = format!("intf_agent_{}", URL_SAFE_NO_PAD.encode(bytes));
    let hash = hash(&secret);
    Ok((secret, hash))
}

/// SHA-256 of a secret, as stored. A plain hash is enough: the secret has 256 random bits,
/// so there is nothing to guess.
pub fn hash(secret: &str) -> TokenHash {
    TokenHash(Sha256::digest(secret.as_bytes()).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_tokens_are_random_prefixed_and_hashed() {
        let a = join_token().expect("rng");
        let b = join_token().expect("rng");
        assert_ne!(a.secret, b.secret);
        assert!(a.secret.starts_with("join_") && a.secret.len() == 5 + 43, "{}", a.secret);
        assert_eq!(a.prefix.0, &a.secret[..9]);
        assert_eq!(a.hash, hash(&a.secret));
        assert_eq!(a.hash.0.len(), 32);
    }
}
