-- intf: SHA-256 of the machine's agent credential, given out once at join. The agent sends
-- it to connect; replacing or clearing it cuts the machine off.
ALTER TABLE machines ADD COLUMN agent_secret_hash BYTEA CHECK (agent_secret_hash IS NULL OR LENGTH(agent_secret_hash) = 32);
CREATE UNIQUE INDEX machines_agent_secret ON machines (agent_secret_hash) WHERE agent_secret_hash IS NOT NULL;
