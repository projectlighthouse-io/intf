-- intf: access rules. A pool either lets all mesh traffic through (allow_all, the phase 1
-- behaviour) or only what a rule allows (default_deny). Rules allow only, have no order,
-- and go from a selector to a selector for a protocol and ports.

ALTER TABLE pools ADD COLUMN access_mode TEXT NOT NULL DEFAULT 'allow_all'
    CHECK (access_mode IN ('allow_all', 'default_deny'));

CREATE TABLE access_rules (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    -- A selector is any machine, one machine of the same pool (checked in code), or a label.
    from_kind TEXT NOT NULL CHECK (from_kind IN ('any_machine', 'machine', 'label')),
    from_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    from_label TEXT CHECK (LENGTH(from_label) BETWEEN 1 AND 63),
    to_kind TEXT NOT NULL CHECK (to_kind IN ('any_machine', 'machine', 'label')),
    to_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    to_label TEXT CHECK (LENGTH(to_label) BETWEEN 1 AND 63),
    protocol TEXT NOT NULL CHECK (protocol IN ('tcp', 'udp', 'icmp', 'any')),
    -- JSON array of {"from": 22, "to": 22}; empty = every port. Ignored for icmp.
    ports TEXT NOT NULL DEFAULT '[]' CHECK (JSON_VALID(ports) AND JSON_TYPE(ports) = 'array'),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK ((from_kind = 'machine') = (from_machine_id IS NOT NULL)),
    CHECK ((from_kind = 'label') = (from_label IS NOT NULL)),
    CHECK ((to_kind = 'machine') = (to_machine_id IS NOT NULL)),
    CHECK ((to_kind = 'label') = (to_label IS NOT NULL))
) STRICT;

CREATE INDEX access_rules_pool ON access_rules (pool_id);

-- What each machine's agent last reported about its firewall.
CREATE TABLE firewall_states (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    -- The policy version (a hash the panel sends) the agent last applied.
    rules_version INTEGER NOT NULL,
    applied_at INTEGER,
    -- Set when the agent couldn't apply the rules and failed closed.
    error TEXT,
    -- Packets dropped for no rule, since the agent started.
    dropped_packets INTEGER NOT NULL DEFAULT 0 CHECK (dropped_packets >= 0),
    updated_at INTEGER NOT NULL
) STRICT;
