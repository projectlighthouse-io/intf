-- intf: what an API token may do (array of scopes) and when it was last used.
ALTER TABLE api_tokens ADD COLUMN scopes JSONB NOT NULL DEFAULT '[]';
ALTER TABLE api_tokens ADD COLUMN last_used_at BIGINT;
