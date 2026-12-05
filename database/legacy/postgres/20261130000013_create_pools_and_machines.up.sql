-- Pools and machines, the Postgres twin of migrations/…13. Conventions for every intf table:
--   times are unix seconds (BIGINT), uuids are v7 made in Rust (UUID), enums are text
--   checked here (the Rust enum is the source of truth), foreign keys never cascade,
--   rows are soft-deleted.

CREATE TABLE pools (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    team_id BIGINT NOT NULL REFERENCES teams (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    -- DNS label: machines are `<machine>.<pool slug>.intf`.
    slug TEXT NOT NULL CHECK (LENGTH(slug) BETWEEN 1 AND 63),
    description TEXT,
    -- This pool's slice of teams.mesh_range. Live pools in a team never overlap:
    -- checked in code inside the insert transaction.
    mesh_cidr TEXT NOT NULL,
    wg_port INTEGER NOT NULL DEFAULT 51820 CHECK (wg_port BETWEEN 1 AND 65535),
    keepalive_secs BIGINT NOT NULL DEFAULT 25 CHECK (keepalive_secs BETWEEN 1 AND 3600),
    -- Must have a public IP. Null until the first machine joins. The foreign key is
    -- added below, once `machines` exists.
    hub_machine_id BIGINT,
    keys_rotated_at BIGINT,
    created_at BIGINT NOT NULL,
    deleted_at BIGINT
);

CREATE UNIQUE INDEX pools_team_slug ON pools (team_id, slug) WHERE deleted_at IS NULL;

CREATE TABLE machines (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    pool_id BIGINT NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    -- Also its hostname on the mesh, so slug rules.
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    kind TEXT NOT NULL CHECK (kind IN ('linux', 'mac', 'raspberry_pi')),
    status TEXT NOT NULL DEFAULT 'joining'
        CHECK (status IN ('joining', 'online', 'offline', 'join_failed', 'removed')),
    note TEXT,
    location TEXT,
    mesh_ip TEXT NOT NULL,
    -- The private key never leaves the machine.
    wg_public_key TEXT NOT NULL UNIQUE,
    joined_at BIGINT,
    removed_at BIGINT,
    created_by BIGINT REFERENCES users (id) ON DELETE RESTRICT,
    created_at BIGINT NOT NULL
);

ALTER TABLE pools
    ADD CONSTRAINT pools_hub_machine FOREIGN KEY (hub_machine_id) REFERENCES machines (id) ON DELETE RESTRICT;

-- Partial: a removed machine frees its name and IP.
CREATE UNIQUE INDEX machines_pool_name ON machines (pool_id, name) WHERE removed_at IS NULL;
CREATE UNIQUE INDEX machines_pool_ip ON machines (pool_id, mesh_ip) WHERE removed_at IS NULL;
CREATE INDEX machines_status ON machines (status);

-- Written on every heartbeat: narrow and apart so those writes don't touch `machines`.
CREATE TABLE machine_presence (
    machine_id BIGINT PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    -- Last seen ip:port, e.g. 81.2.3.4:41641.
    wg_endpoint TEXT,
    -- Null when behind NAT; required to be a hub.
    public_ip TEXT,
    behind_nat BOOLEAN NOT NULL DEFAULT TRUE,
    last_handshake_at BIGINT,
    last_seen_at BIGINT,
    updated_at BIGINT NOT NULL
);

-- Reported by the agent at connect and when they change.
CREATE TABLE machine_facts (
    machine_id BIGINT PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    arch TEXT CHECK (arch IN ('x86_64', 'aarch64', 'armv7')),
    os TEXT,
    kernel TEXT,
    agent_version TEXT,
    cpu_cores INTEGER CHECK (cpu_cores > 0),
    memory_bytes BIGINT CHECK (memory_bytes >= 0),
    disk_bytes BIGINT CHECK (disk_bytes >= 0),
    reported_at BIGINT NOT NULL
);

CREATE TABLE machine_labels (
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    label TEXT NOT NULL CHECK (LENGTH(label) BETWEEN 1 AND 63),
    PRIMARY KEY (machine_id, label)
);

CREATE INDEX machine_labels_label ON machine_labels (label);
