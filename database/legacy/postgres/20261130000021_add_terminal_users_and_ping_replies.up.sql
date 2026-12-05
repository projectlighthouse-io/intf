-- intf: the Unix users a machine's agent allows terminals for (array; empty = off),
-- and each ping run's replies (array of ms or null; NULL while the run is going).
ALTER TABLE machine_facts ADD COLUMN terminal_users JSONB NOT NULL DEFAULT '[]'
    CHECK (JSONB_TYPEOF(terminal_users) = 'array');
ALTER TABLE ping_runs ADD COLUMN replies JSONB;
