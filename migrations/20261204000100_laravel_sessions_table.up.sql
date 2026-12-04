-- intf: sessions move to Laravel's `database` session driver and its table, as
-- `laravel::session::table!()` makes it (docs/models-plan.md, "Sessions on Laravel's table"):
-- id, user_id, ip_address, user_agent, payload (the session's JSON), last_activity (Laravel's
-- SQLite timestamp text, UTC). It replaces our own `intf` driver's columns (data, expires_at,
-- public_id, ip, last_seen_at).
--
-- Rows carry over, so nobody is signed out:
--   * payload is `data` as text (Laravel's session JSON, or a toolkit session's JSON that
--     `legacy_sign_in` still reads), with the row's public id put into it as `_public_id`,
--     where the browser list now reads it.
--   * last_activity is `last_seen_at` (the time of the row's last write, so a session expires
--     when it did before); a row without one counts back from `expires_at` by the default
--     lifetime, 14 days.
--   * Expired rows, and rows whose data isn't a JSON object (nothing reads them), are dropped.
CREATE TABLE sessions_new (
    id VARCHAR NOT NULL PRIMARY KEY,
    user_id INTEGER,
    ip_address VARCHAR,
    user_agent TEXT,
    payload TEXT NOT NULL,
    last_activity DATETIME NOT NULL
);
INSERT INTO sessions_new (id, user_id, ip_address, user_agent, payload, last_activity)
SELECT
    id,
    user_id,
    ip,
    user_agent,
    CASE
        WHEN public_id IS NULL THEN JSON(CAST(data AS TEXT))
        ELSE JSON_SET(CAST(data AS TEXT), '$._public_id', public_id)
    END,
    STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', COALESCE(last_seen_at, expires_at - 1209600), 'unixepoch')
FROM sessions
WHERE expires_at > CAST(STRFTIME('%s', 'now') AS INTEGER)
    AND JSON_VALID(CAST(data AS TEXT))
    AND JSON_TYPE(CAST(data AS TEXT)) = 'object';
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_user_id_index ON sessions (user_id);
CREATE INDEX sessions_last_activity_index ON sessions (last_activity);
