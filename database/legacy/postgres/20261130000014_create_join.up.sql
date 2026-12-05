-- Join tokens and the attempts made with them.

CREATE TABLE join_tokens (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    pool_id BIGINT NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 100),
    -- First characters, shown so people can tell tokens apart, e.g. join_r8Vn.
    prefix TEXT NOT NULL,
    -- SHA-256 of the token. The token itself is shown once and never stored.
    token_hash BYTEA NOT NULL UNIQUE CHECK (LENGTH(token_hash) = 32),
    kind TEXT NOT NULL DEFAULT 'single_use' CHECK (kind IN ('single_use', 'reusable')),
    max_uses BIGINT NOT NULL DEFAULT 1 CHECK (max_uses >= 1 AND (kind = 'reusable' OR max_uses = 1)),
    use_count BIGINT NOT NULL DEFAULT 0 CHECK (use_count BETWEEN 0 AND max_uses),
    -- Labels given to machines that join with this token.
    default_labels JSONB NOT NULL DEFAULT '[]' CHECK (JSONB_TYPEOF(default_labels) = 'array'),
    expires_at BIGINT NOT NULL,
    revoked_at BIGINT,
    created_by BIGINT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at BIGINT NOT NULL
);

CREATE INDEX join_tokens_pool ON join_tokens (pool_id);

CREATE TABLE join_attempts (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    join_token_id BIGINT NOT NULL REFERENCES join_tokens (id) ON DELETE RESTRICT,
    -- Null if rejected before a machine row exists.
    machine_id BIGINT REFERENCES machines (id) ON DELETE RESTRICT,
    source_ip TEXT,
    -- All five steps, in order: [{"step", "status", "started_at", "finished_at"}, ...].
    steps JSONB NOT NULL CHECK (JSONB_TYPEOF(steps) = 'array'),
    -- {"step", "at", "code", ...}; null when nothing failed.
    last_error JSONB,
    created_at BIGINT NOT NULL
);

CREATE INDEX join_attempts_token ON join_attempts (join_token_id);
CREATE INDEX join_attempts_machine ON join_attempts (machine_id);
