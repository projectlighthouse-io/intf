-- What the provider last reported, and when the account was last used to sign in (unix seconds).
ALTER TABLE social_accounts
    ADD COLUMN email TEXT,
    ADD COLUMN username TEXT,
    ADD COLUMN avatar_url TEXT,
    ADD COLUMN last_used_at BIGINT;
