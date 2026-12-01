-- intf: agent rollouts. A release is the set of signed agent binaries shipped with the
-- panel build (its version is the panel's), so only the rollout itself is kept: one row per
-- machine, updated one at a time in `position` order, the hub last.
CREATE TABLE agent_rollouts (
    version TEXT NOT NULL CHECK (LENGTH(version) BETWEEN 1 AND 64),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'updating', 'done', 'rolled_back', 'failed')),
    position INTEGER NOT NULL,
    started_at INTEGER,
    finished_at INTEGER,
    error TEXT,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (version, machine_id)
) STRICT;

CREATE INDEX agent_rollouts_status ON agent_rollouts (status);
