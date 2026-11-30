-- Join tokens and the attempts made with them.

CREATE TABLE join_tokens (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 100),
    -- First characters, shown so people can tell tokens apart, e.g. join_r8Vn.
    prefix TEXT NOT NULL,
    -- SHA-256 of the token. The token itself is shown once and never stored.
    token_hash BLOB NOT NULL UNIQUE CHECK (LENGTH(token_hash) = 32),
    kind TEXT NOT NULL DEFAULT 'single_use' CHECK (kind IN ('single_use', 'reusable')),
    max_uses INTEGER NOT NULL DEFAULT 1 CHECK (max_uses >= 1 AND (kind = 'reusable' OR max_uses = 1)),
    use_count INTEGER NOT NULL DEFAULT 0 CHECK (use_count BETWEEN 0 AND max_uses),
    -- JSON array of labels given to machines that join with this token.
    default_labels TEXT NOT NULL DEFAULT '[]' CHECK (JSON_VALID(default_labels) AND JSON_TYPE(default_labels) = 'array'),
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX join_tokens_pool ON join_tokens (pool_id);

CREATE TABLE join_attempts (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    join_token_id INTEGER NOT NULL REFERENCES join_tokens (id) ON DELETE RESTRICT,
    -- Null if rejected before a machine row exists.
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    source_ip TEXT,
    -- All five steps, in order: [{"step", "status", "started_at", "finished_at"}, ...].
    steps TEXT NOT NULL CHECK (JSON_VALID(steps) AND JSON_TYPE(steps) = 'array'),
    -- {"step", "at", "code", ...}; null when nothing failed.
    last_error TEXT CHECK (last_error IS NULL OR JSON_VALID(last_error)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX join_attempts_token ON join_attempts (join_token_id);
CREATE INDEX join_attempts_machine ON join_attempts (machine_id);
