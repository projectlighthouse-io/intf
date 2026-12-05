-- Accounts made through social login have no password until they set one.
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;
