-- intf: logs, the Postgres twin of migrations/…28. Each machine ships the journald units or
-- files picked for it; lines are kept per pool for log_retention_days and searchable through
-- a generated tsvector with a GIN index.

ALTER TABLE pools ADD COLUMN log_retention_days INTEGER NOT NULL DEFAULT 7
    CHECK (log_retention_days BETWEEN 1 AND 365);

CREATE TABLE log_sources (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('journald_unit', 'file')),
    -- A unit such as nginx.service, or an absolute path the agent allows.
    target TEXT NOT NULL CHECK (LENGTH(target) BETWEEN 1 AND 255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    -- Lines dropped (too many, or the agent fell behind) since the source was added.
    dropped_lines BIGINT NOT NULL DEFAULT 0 CHECK (dropped_lines >= 0),
    -- Why the agent can't read it, if it can't.
    error TEXT,
    created_at BIGINT NOT NULL,
    UNIQUE (machine_id, kind, target)
);

CREATE TABLE log_lines (
    id BIGSERIAL PRIMARY KEY,
    log_source_id BIGINT NOT NULL REFERENCES log_sources (id) ON DELETE RESTRICT,
    logged_at BIGINT NOT NULL,
    level TEXT NOT NULL CHECK (level IN ('debug', 'info', 'notice', 'warning', 'error', 'critical')),
    message TEXT NOT NULL,
    message_tsv TSVECTOR GENERATED ALWAYS AS (TO_TSVECTOR('simple', message)) STORED
);

CREATE INDEX log_lines_source ON log_lines (log_source_id, logged_at);
CREATE INDEX log_lines_search ON log_lines USING GIN (message_tsv);
