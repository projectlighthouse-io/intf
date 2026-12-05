-- intf: what an API token may do (JSON array of scopes) and when it was last used.
ALTER TABLE api_tokens ADD COLUMN scopes TEXT NOT NULL DEFAULT '[]';
ALTER TABLE api_tokens ADD COLUMN last_used_at INTEGER;
