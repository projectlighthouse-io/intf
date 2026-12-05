-- intf: sessions move to Laravel's `database` session driver and its table, as
-- `laravel::session::table!()` makes it (docs/models-plan.md, "Sessions on Laravel's table"):
-- id, user_id, ip_address, user_agent, payload (the session's JSON), last_activity
-- (`timestamp(6) without time zone`, UTC). It replaces our own `intf` driver's columns (data,
-- expires_at, public_id, ip, last_seen_at).
--
-- Rows carry over, so nobody is signed out:
--   * payload is `data` as text (Laravel's session JSON, or a toolkit session's JSON that
--     `legacy_sign_in` still reads), with the row's public id put into it as `_public_id`,
--     where the browser list now reads it.
--   * last_activity is `last_seen_at` (the time of the row's last write, so a session expires
--     when it did before); a row without one counts back from `expires_at` by the default
--     lifetime, 14 days.
--   * Expired rows, and rows whose data isn't a UTF-8 JSON object (nothing reads them), are
--     dropped.
ALTER TABLE sessions RENAME TO sessions_old;
ALTER INDEX sessions_pkey RENAME TO sessions_old_pkey;

DELETE FROM sessions_old WHERE expires_at <= EXTRACT(EPOCH FROM NOW());
DO $$
DECLARE
    old RECORD;
BEGIN
    FOR old IN SELECT id, data FROM sessions_old LOOP
        BEGIN
            IF JSONB_TYPEOF(CONVERT_FROM(old.data, 'UTF8')::JSONB) <> 'object' THEN
                DELETE FROM sessions_old WHERE id = old.id;
            END IF;
        EXCEPTION WHEN OTHERS THEN
            DELETE FROM sessions_old WHERE id = old.id;
        END;
    END LOOP;
END
$$;

CREATE TABLE sessions (
    id VARCHAR(255) PRIMARY KEY,
    user_id BIGINT,
    ip_address VARCHAR(45),
    user_agent TEXT,
    payload TEXT NOT NULL,
    last_activity TIMESTAMP(6) WITHOUT TIME ZONE NOT NULL
);
CREATE INDEX sessions_user_id_index ON sessions (user_id);
CREATE INDEX sessions_last_activity_index ON sessions (last_activity);

INSERT INTO sessions (id, user_id, ip_address, user_agent, payload, last_activity)
SELECT
    id,
    user_id,
    LEFT(ip, 45),
    user_agent,
    CASE
        WHEN public_id IS NULL THEN CONVERT_FROM(data, 'UTF8')
        ELSE JSONB_SET(CONVERT_FROM(data, 'UTF8')::JSONB, '{_public_id}', TO_JSONB(public_id::TEXT))::TEXT
    END,
    TO_TIMESTAMP(COALESCE(last_seen_at, expires_at - 1209600)) AT TIME ZONE 'UTC'
FROM sessions_old
WHERE LENGTH(id) <= 255;

DROP TABLE sessions_old;
