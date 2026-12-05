-- intf: logs. Each machine ships the journald units or files picked for it; lines are kept
-- per pool for log_retention_days and searchable through an FTS5 index over their text.

ALTER TABLE pools ADD COLUMN log_retention_days INTEGER NOT NULL DEFAULT 7
    CHECK (log_retention_days BETWEEN 1 AND 365);

CREATE TABLE log_sources (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('journald_unit', 'file')),
    -- A unit such as nginx.service, or an absolute path the agent allows.
    target TEXT NOT NULL CHECK (LENGTH(target) BETWEEN 1 AND 255),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    -- Lines dropped (too many, or the agent fell behind) since the source was added.
    dropped_lines INTEGER NOT NULL DEFAULT 0 CHECK (dropped_lines >= 0),
    -- Why the agent can't read it, if it can't.
    error TEXT,
    created_at INTEGER NOT NULL,
    UNIQUE (machine_id, kind, target)
) STRICT;

CREATE TABLE log_lines (
    id INTEGER PRIMARY KEY,
    log_source_id INTEGER NOT NULL REFERENCES log_sources (id) ON DELETE RESTRICT,
    logged_at INTEGER NOT NULL,
    level TEXT NOT NULL CHECK (level IN ('debug', 'info', 'notice', 'warning', 'error', 'critical')),
    message TEXT NOT NULL
) STRICT;

CREATE INDEX log_lines_source ON log_lines (log_source_id, logged_at);

-- Full text over message, kept in step with log_lines by the triggers below.
CREATE VIRTUAL TABLE log_lines_fts USING fts5 (message, content = 'log_lines', content_rowid = 'id');

CREATE TRIGGER log_lines_fts_insert AFTER INSERT ON log_lines BEGIN
    INSERT INTO log_lines_fts (rowid, message) VALUES (new.id, new.message);
END;

CREATE TRIGGER log_lines_fts_delete AFTER DELETE ON log_lines BEGIN
    INSERT INTO log_lines_fts (log_lines_fts, rowid, message) VALUES ('delete', old.id, old.message);
END;
