-- Passkeys (`passkeys`). Times are unix seconds. Deleting a user needs these
-- rows gone first (`Passkeys::delete_all`): no cascades.
CREATE TABLE passkeys (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Names the passkey in URLs and JSON (`db::Uuid<Passkey>`), 16 bytes.
    public_id BLOB NOT NULL UNIQUE,
    user_id INTEGER NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    -- The WebAuthn credential id; one account per credential.
    credential_id BLOB NOT NULL UNIQUE,
    -- The user's WebAuthn user handle (random, the same on all their passkeys), 16 bytes.
    user_handle BLOB NOT NULL,
    -- webauthn-rs `Passkey` as JSON: public key, algorithm, counter, backup flags.
    credential TEXT NOT NULL,
    last_used_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX passkeys_user ON passkeys (user_id);
