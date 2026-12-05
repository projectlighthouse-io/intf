-- Two-factor authentication (`factor2`). Times are unix seconds. Deleting a
-- user needs these rows gone first (`TwoFactor::disable`): no cascades.
CREATE TABLE totp_secrets (
    user_id BIGINT PRIMARY KEY REFERENCES users (id),
    -- Sealed with `crypt` (APP_KEY), bound to the user id; never the plain secret.
    secret_encrypted BYTEA NOT NULL,
    -- Null until the first valid code: until then logins do not ask for one.
    confirmed_at BIGINT,
    -- The last accepted time step; a code for it or an older one is a replay.
    last_used_step BIGINT,
    created_at BIGINT NOT NULL
);

CREATE TABLE backup_codes (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users (id),
    -- SHA-256 of the code; the codes themselves are shown once.
    code_hash BYTEA NOT NULL,
    used_at BIGINT
);

CREATE INDEX backup_codes_user ON backup_codes (user_id);

CREATE TABLE trusted_devices (
    id BIGSERIAL PRIMARY KEY,
    -- Names the device in URLs and JSON (`db::Uuid<TrustedDevice>`).
    uuid UUID NOT NULL UNIQUE,
    user_id BIGINT NOT NULL REFERENCES users (id),
    -- SHA-256 of the token in the signed `two_factor_trusted` cookie.
    token_hash BYTEA NOT NULL UNIQUE,
    user_agent TEXT,
    ip TEXT,
    expires_at BIGINT NOT NULL,
    last_used_at BIGINT,
    created_at BIGINT NOT NULL
);

CREATE INDEX trusted_devices_user ON trusted_devices (user_id);
