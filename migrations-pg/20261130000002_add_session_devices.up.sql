-- Browsers & devices: who a session belongs to and where it was last seen.
-- Times are unix seconds; `ip` is text. No foreign key: sessions come before users.
ALTER TABLE sessions
    ADD COLUMN user_id BIGINT,
    -- Names the session in URLs and JSON; the session id never leaves the cookie.
    ADD COLUMN public_id UUID,
    ADD COLUMN user_agent TEXT,
    ADD COLUMN ip TEXT,
    ADD COLUMN last_seen_at BIGINT;

CREATE INDEX sessions_user_id ON sessions (user_id);
