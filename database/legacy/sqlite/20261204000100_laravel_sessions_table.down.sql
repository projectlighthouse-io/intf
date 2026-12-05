-- Back to the `intf` driver's table. Rows carry over: data is the payload (its `_public_id`
-- stays in it and fills public_id), last_seen_at is last_activity, and expires_at is
-- last_activity plus the default lifetime, 14 days.
CREATE TABLE sessions_old (
    id TEXT PRIMARY KEY,
    data BLOB NOT NULL,
    expires_at INTEGER NOT NULL,
    user_id INTEGER,
    public_id TEXT CHECK (LENGTH(public_id) = 36),
    user_agent TEXT,
    ip TEXT,
    last_seen_at INTEGER
);
INSERT INTO sessions_old (id, data, expires_at, user_id, public_id, user_agent, ip, last_seen_at)
SELECT
    id,
    CAST(payload AS BLOB),
    CAST(STRFTIME('%s', last_activity) AS INTEGER) + 1209600,
    user_id,
    CASE
        WHEN JSON_VALID(payload) AND LENGTH(JSON_EXTRACT(payload, '$._public_id')) = 36
            THEN JSON_EXTRACT(payload, '$._public_id')
    END,
    user_agent,
    ip_address,
    CAST(STRFTIME('%s', last_activity) AS INTEGER)
FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_old RENAME TO sessions;
CREATE INDEX sessions_expires_at ON sessions (expires_at);
CREATE INDEX sessions_user_id ON sessions (user_id);
