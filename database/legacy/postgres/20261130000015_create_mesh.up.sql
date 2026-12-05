-- Links between machines, health samples, agent connections, pings and terminals.

-- One row per pair, smaller machine id first.
CREATE TABLE mesh_links (
    id BIGSERIAL PRIMARY KEY,
    pool_id BIGINT NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    machine_a_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    machine_b_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    path TEXT NOT NULL CHECK (path IN ('via_hub', 'direct', 'relayed')),
    last_handshake_at BIGINT,
    latency_ms DOUBLE PRECISION CHECK (latency_ms >= 0),
    rx_bytes BIGINT NOT NULL DEFAULT 0 CHECK (rx_bytes >= 0),
    tx_bytes BIGINT NOT NULL DEFAULT 0 CHECK (tx_bytes >= 0),
    updated_at BIGINT NOT NULL,
    CHECK (machine_a_id < machine_b_id),
    UNIQUE (machine_a_id, machine_b_id)
);

CREATE INDEX mesh_links_pool ON mesh_links (pool_id);

-- Time series. A retention job deletes old rows by recorded_at.
CREATE TABLE machine_metrics (
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    recorded_at BIGINT NOT NULL,
    cpu_pct DOUBLE PRECISION CHECK (cpu_pct BETWEEN 0 AND 100),
    load_1m DOUBLE PRECISION CHECK (load_1m >= 0),
    mem_used_bytes BIGINT CHECK (mem_used_bytes >= 0),
    disk_used_bytes BIGINT CHECK (disk_used_bytes >= 0),
    temp_c DOUBLE PRECISION,
    PRIMARY KEY (machine_id, recorded_at)
);

CREATE INDEX machine_metrics_recorded ON machine_metrics (recorded_at);

CREATE TABLE agent_connections (
    id BIGSERIAL PRIMARY KEY,
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    agent_version TEXT,
    remote_addr TEXT,
    connected_at BIGINT NOT NULL,
    disconnected_at BIGINT,
    disconnect_reason TEXT CHECK (
        disconnect_reason IN ('agent_stopped', 'network_lost', 'server_restart', 'replaced', 'removed')
    )
);

CREATE INDEX agent_connections_machine ON agent_connections (machine_id);

CREATE TABLE ping_runs (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    -- Null = sent from the control plane.
    from_machine_id BIGINT REFERENCES machines (id) ON DELETE RESTRICT,
    to_machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    requested_by BIGINT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    sent BIGINT NOT NULL CHECK (sent >= 0),
    received BIGINT NOT NULL CHECK (received BETWEEN 0 AND sent),
    avg_ms DOUBLE PRECISION CHECK (avg_ms >= 0),
    created_at BIGINT NOT NULL
);

CREATE INDEX ping_runs_to ON ping_runs (to_machine_id);

CREATE TABLE terminal_sessions (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    unix_user TEXT NOT NULL CHECK (LENGTH(unix_user) BETWEEN 1 AND 32),
    started_at BIGINT NOT NULL,
    ended_at BIGINT,
    end_reason TEXT CHECK (end_reason IN ('closed', 'idle_timeout', 'disconnected', 'machine_offline'))
);

CREATE INDEX terminal_sessions_machine ON terminal_sessions (machine_id);
