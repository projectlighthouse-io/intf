-- Email verification. Times are unix seconds.
ALTER TABLE users ADD COLUMN email_verified_at INTEGER;

-- Links that verify an address: a new account's, or one the user changes to
-- (it replaces `users.email` once verified). Only SHA-256 hashes of the tokens.
CREATE TABLE email_verifications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    email TEXT NOT NULL COLLATE NOCASE,
    token_hash BLOB NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    verified_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX email_verifications_user ON email_verifications (user_id);
