-- The team each user picked. Kept on users so every app instance and
-- device agrees. No foreign key: a deleted team leaves a stale id, and
-- teams clears it on the next request (SQLite cannot drop a column that
-- has one).
ALTER TABLE users ADD COLUMN current_team_id BIGINT;
