-- intf: a machine's last heartbeat before it went offline, so "back online" can say for how long.
ALTER TABLE machine_presence ADD COLUMN offline_since INTEGER;
