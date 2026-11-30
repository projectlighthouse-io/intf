-- intf: when the password last changed, shown on the account page. Unix seconds.
alter table users add column password_changed_at integer;
