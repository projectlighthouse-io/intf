//! Identity for intf beyond what Laravel for Rust's auth gives: teams, two-factor sign-in
//! (TOTP, backup codes, trusted browsers) and passkeys, on the tables the toolkit crates used,
//! byte for byte. [`legacy`] reads what the toolkit wrote (encrypted secrets, signed and
//! encrypted cookies), so nothing stored has to be migrated.

pub mod legacy;
