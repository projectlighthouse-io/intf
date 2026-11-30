-- intf: what an API token may do (JSON array of scopes) and when it was last used.
alter table api_tokens add column scopes text not null default '[]';
alter table api_tokens add column last_used_at integer;
