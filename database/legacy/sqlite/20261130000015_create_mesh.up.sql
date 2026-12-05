-- Links between machines, health samples, agent connections, pings and terminals.

-- One row per pair, smaller machine id first.
CREATE TABLE mesh_links (
    id INTEGER PRIMARY KEY,
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    machine_a_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    machine_b_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    path TEXT NOT NULL CHECK (path IN ('via_hub', 'direct', 'relayed')),
    last_handshake_at INTEGER,
    latency_ms REAL CHECK (latency_ms >= 0),
    rx_bytes INTEGER NOT NULL DEFAULT 0 CHECK (rx_bytes >= 0),
    tx_bytes INTEGER NOT NULL DEFAULT 0 CHECK (tx_bytes >= 0),
    updated_at INTEGER NOT NULL,
    CHECK (machine_a_id < machine_b_id),
    UNIQUE (machine_a_id, machine_b_id)
) STRICT;

CREATE INDEX mesh_links_pool ON mesh_links (pool_id);

-- Time series. A retention job deletes old rows by recorded_at.
CREATE TABLE machine_metrics (
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    recorded_at INTEGER NOT NULL,
    cpu_pct REAL CHECK (cpu_pct BETWEEN 0 AND 100),
    load_1m REAL CHECK (load_1m >= 0),
    mem_used_bytes INTEGER CHECK (mem_used_bytes >= 0),
    disk_used_bytes INTEGER CHECK (disk_used_bytes >= 0),
    temp_c REAL,
    PRIMARY KEY (machine_id, recorded_at)
) STRICT, WITHOUT ROWID;

CREATE INDEX machine_metrics_recorded ON machine_metrics (recorded_at);

CREATE TABLE agent_connections (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    agent_version TEXT,
    remote_addr TEXT,
    connected_at INTEGER NOT NULL,
    disconnected_at INTEGER,
    disconnect_reason TEXT CHECK (
        disconnect_reason IN ('agent_stopped', 'network_lost', 'server_restart', 'replaced', 'removed')
    )
) STRICT;

CREATE INDEX agent_connections_machine ON agent_connections (machine_id);

CREATE TABLE ping_runs (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    -- Null = sent from the control plane.
    from_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    to_machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    requested_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    sent INTEGER NOT NULL CHECK (sent >= 0),
    received INTEGER NOT NULL CHECK (received BETWEEN 0 AND sent),
    avg_ms REAL CHECK (avg_ms >= 0),
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX ping_runs_to ON ping_runs (to_machine_id);

CREATE TABLE terminal_sessions (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    unix_user TEXT NOT NULL CHECK (LENGTH(unix_user) BETWEEN 1 AND 32),
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    end_reason TEXT CHECK (end_reason IN ('closed', 'idle_timeout', 'disconnected', 'machine_offline'))
) STRICT;

CREATE INDEX terminal_sessions_machine ON terminal_sessions (machine_id);
