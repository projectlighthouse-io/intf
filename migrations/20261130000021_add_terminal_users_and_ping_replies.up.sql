-- intf: the Unix users a machine's agent allows terminals for (JSON array; empty = off),
-- and each ping run's replies (JSON array of ms or null; NULL while the run is going).
ALTER TABLE machine_facts ADD COLUMN terminal_users TEXT NOT NULL DEFAULT '[]'
    CHECK (JSON_VALID(terminal_users) AND JSON_TYPE(terminal_users) = 'array');
ALTER TABLE ping_runs ADD COLUMN replies TEXT CHECK (replies IS NULL OR JSON_VALID(replies));
