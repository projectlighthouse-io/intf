-- intf: SHA-256 of the machine's agent credential, given out once at join. The agent sends
-- it to connect; replacing or clearing it cuts the machine off.
alter table machines add column agent_secret_hash blob check (agent_secret_hash is null or length(agent_secret_hash) = 32);
create unique index machines_agent_secret on machines (agent_secret_hash) where agent_secret_hash is not null;
