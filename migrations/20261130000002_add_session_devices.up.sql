-- Browsers & devices: who a session belongs to and where it was last seen.
-- Times are unix seconds; `public_id` is 16 bytes. No foreign key: sessions come before users.
ALTER TABLE sessions ADD COLUMN user_id INTEGER;
ALTER TABLE sessions ADD COLUMN public_id BLOB;
ALTER TABLE sessions ADD COLUMN user_agent TEXT;
ALTER TABLE sessions ADD COLUMN ip TEXT;
ALTER TABLE sessions ADD COLUMN last_seen_at INTEGER;

CREATE INDEX sessions_user_id ON sessions (user_id);
