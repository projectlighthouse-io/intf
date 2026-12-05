-- Back to the `intf` driver's table. Rows carry over: data is the payload (its `_public_id`
-- stays in it and fills public_id), last_seen_at is last_activity, and expires_at is
-- last_activity plus the default lifetime, 14 days.
ALTER TABLE sessions RENAME TO sessions_new;
ALTER INDEX sessions_pkey RENAME TO sessions_new_pkey;

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    data BYTEA NOT NULL,
    expires_at BIGINT NOT NULL,
    user_id BIGINT,
    public_id UUID,
    user_agent TEXT,
    ip TEXT,
    last_seen_at BIGINT
);
CREATE INDEX sessions_expires_at ON sessions (expires_at);
CREATE INDEX sessions_user_id ON sessions (user_id);

INSERT INTO sessions (id, data, expires_at, user_id, public_id, user_agent, ip, last_seen_at)
SELECT
    id,
    CONVERT_TO(payload, 'UTF8'),
    CAST(EXTRACT(EPOCH FROM last_activity AT TIME ZONE 'UTC') AS BIGINT) + 1209600,
    user_id,
    CASE
        WHEN payload ~ '"_public_id":\s*"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"'
            THEN CAST(SUBSTRING(payload FROM '"_public_id":\s*"([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})"') AS UUID)
    END,
    user_agent,
    ip_address,
    CAST(EXTRACT(EPOCH FROM last_activity AT TIME ZONE 'UTC') AS BIGINT)
FROM sessions_new;

DROP TABLE sessions_new;
