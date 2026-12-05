DROP INDEX sessions_user_id;
ALTER TABLE sessions DROP COLUMN user_id, DROP COLUMN public_id, DROP COLUMN user_agent, DROP COLUMN ip, DROP COLUMN last_seen_at;
