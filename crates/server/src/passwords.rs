//! Checking a password against a stored hash. Hashes the toolkit wrote are argon2id
//! (`$argon2…`); Laravel writes and checks bcrypt. Both verify, so nobody is locked out, and
//! an argon2 hash is replaced with bcrypt at the next sign-in. The argon2 check stays for good:
//! someone who never signs in again keeps their old hash.

use argon2::{Argon2, PasswordHash, PasswordVerifier};

/// What a password check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// Wrong password, or a hash that can't be read.
    NoMatch,
    /// Right. `rehash`: store `laravel::hash::make(password)` now.
    Match {
        /// The stored hash is argon2 or a weaker bcrypt than today's.
        rehash: bool,
    },
}

/// Check `password` against `hash`, argon2 or bcrypt.
pub async fn check(password: &str, hash: &str) -> Check {
    if hash.starts_with("$argon2") {
        let (password, hash) = (password.to_owned(), hash.to_owned());
        // Argon2 is deliberately slow: off the async threads.
        let ok = tokio::task::spawn_blocking(move || {
            PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        })
        .await
        .unwrap_or(false);
        return if ok { Check::Match { rehash: true } } else { Check::NoMatch };
    }
    if laravel::hash::check(password, hash).await {
        Check::Match { rehash: laravel::hash::needs_rehash(hash) }
    } else {
        Check::NoMatch
    }
}
