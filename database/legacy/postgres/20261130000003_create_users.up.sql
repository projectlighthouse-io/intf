-- intf: emails compare case-insensitively (SQLite: COLLATE NOCASE).
CREATE EXTENSION IF NOT EXISTS CITEXT;

CREATE TABLE users (
    id BIGSERIAL PRIMARY KEY,
    -- Names the user in URLs and JSON (`db::Uuid<User>`); `id` stays internal.
    uuid UUID NOT NULL UNIQUE,
    name TEXT,
    email CITEXT NOT NULL UNIQUE,
    -- Null for accounts without a password (social login, passkeys only).
    password_hash TEXT,
    remember_token TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- API tokens (`.tokens()` on the auth layer). Only SHA-256 hashes are stored.
CREATE TABLE api_tokens (
    id BIGSERIAL PRIMARY KEY,
    -- The UUIDv7 that names the token in URLs and JSON (`db::Uuid<ApiToken>`).
    uuid UUID NOT NULL UNIQUE,
    user_id BIGINT NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Password reset tokens: one per user, SHA-256 hash, unix-seconds creation time.
CREATE TABLE password_resets (
    user_id BIGINT PRIMARY KEY REFERENCES users (id),
    token_hash TEXT NOT NULL,
    created_at BIGINT NOT NULL
);
