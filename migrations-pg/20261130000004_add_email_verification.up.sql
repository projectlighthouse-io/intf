-- Email verification. Times are unix seconds.
ALTER TABLE users ADD COLUMN email_verified_at BIGINT;

-- Links that verify an address: a new account's, or one the user changes to
-- (it replaces `users.email` once verified). Only SHA-256 hashes of the tokens.
CREATE TABLE email_verifications (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users (id),
    email CITEXT NOT NULL,
    token_hash BYTEA NOT NULL UNIQUE,
    expires_at BIGINT NOT NULL,
    verified_at BIGINT,
    created_at BIGINT NOT NULL
);

CREATE INDEX email_verifications_user ON email_verifications (user_id);
