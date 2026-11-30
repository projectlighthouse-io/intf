-- intf: the Unix users a machine's agent allows terminals for (JSON array; empty = off),
-- and each ping run's replies (JSON array of ms or null; NULL while the run is going).
alter table machine_facts add column terminal_users text not null default '[]'
    check (json_valid(terminal_users) and json_type(terminal_users) = 'array');
alter table ping_runs add column replies text check (replies is null or json_valid(replies));
