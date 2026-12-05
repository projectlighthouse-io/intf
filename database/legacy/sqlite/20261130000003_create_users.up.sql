CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Names the user in URLs and JSON (`db::Uuid<User>`); `id` stays internal.
    uuid BLOB NOT NULL UNIQUE,
    name TEXT,
    -- NOCASE (intf): Ada@x.com and ada@x.com are one account, for uniqueness and lookups.
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    -- Null for accounts without a password (social login, passkeys only).
    password_hash TEXT,
    remember_token TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- API tokens (`.tokens()` on the auth layer). Only SHA-256 hashes are stored.
CREATE TABLE api_tokens (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The UUIDv7 that names the token in URLs and JSON (`db::Uuid<ApiToken>`).
    uuid BLOB NOT NULL UNIQUE,
    user_id INTEGER NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Password reset tokens: one per user, SHA-256 hash, unix-seconds creation time.
CREATE TABLE password_resets (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    token_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
