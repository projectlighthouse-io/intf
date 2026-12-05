-- Two-factor authentication (`factor2`). Times are unix seconds. Deleting a
-- user needs these rows gone first (`TwoFactor::disable`): no cascades.
CREATE TABLE totp_secrets (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    -- Sealed with `crypt` (APP_KEY), bound to the user id; never the plain secret.
    secret_encrypted BLOB NOT NULL,
    -- Null until the first valid code: until then logins do not ask for one.
    confirmed_at INTEGER,
    -- The last accepted time step; a code for it or an older one is a replay.
    last_used_step INTEGER,
    created_at INTEGER NOT NULL
);

CREATE TABLE backup_codes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    -- SHA-256 of the code; the codes themselves are shown once.
    code_hash BLOB NOT NULL,
    used_at INTEGER
);

CREATE INDEX backup_codes_user ON backup_codes (user_id);

CREATE TABLE trusted_devices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Names the device in URLs and JSON (`db::Uuid<TrustedDevice>`), 16 bytes.
    uuid BLOB NOT NULL UNIQUE,
    user_id INTEGER NOT NULL REFERENCES users (id),
    -- SHA-256 of the token in the signed `two_factor_trusted` cookie.
    token_hash BLOB NOT NULL UNIQUE,
    user_agent TEXT,
    ip TEXT,
    expires_at INTEGER NOT NULL,
    last_used_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX trusted_devices_user ON trusted_devices (user_id);
