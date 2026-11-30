-- What the provider last reported, and when the account was last used to sign in (unix seconds).
ALTER TABLE social_accounts ADD COLUMN email TEXT;
ALTER TABLE social_accounts ADD COLUMN username TEXT;
ALTER TABLE social_accounts ADD COLUMN avatar_url TEXT;
ALTER TABLE social_accounts ADD COLUMN last_used_at INTEGER;
