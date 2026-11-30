-- intf: when the password last changed, shown on the account page. Unix seconds.
ALTER TABLE users ADD COLUMN password_changed_at INTEGER;
