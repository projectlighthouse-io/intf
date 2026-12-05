-- intf: agent rollouts. A release is the set of signed agent binaries shipped with the
-- panel build (its version is the panel's), so only the rollout itself is kept: one row per
-- machine, updated one at a time in `position` order, the hub last.
CREATE TABLE agent_rollouts (
    version TEXT NOT NULL CHECK (LENGTH(version) BETWEEN 1 AND 64),
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'updating', 'done', 'rolled_back', 'failed')),
    position BIGINT NOT NULL,
    started_at BIGINT,
    finished_at BIGINT,
    error TEXT,
    created_by BIGINT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (version, machine_id)
);

CREATE INDEX agent_rollouts_status ON agent_rollouts (status);
