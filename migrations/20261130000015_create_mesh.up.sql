-- Links between machines, health samples, agent connections, pings and terminals.

-- One row per pair, smaller machine id first.
create table mesh_links (
    id integer primary key,
    pool_id integer not null references pools (id) on delete restrict,
    machine_a_id integer not null references machines (id) on delete restrict,
    machine_b_id integer not null references machines (id) on delete restrict,
    path text not null check (path in ('via_hub', 'direct', 'relayed')),
    last_handshake_at integer,
    latency_ms real check (latency_ms >= 0),
    rx_bytes integer not null default 0 check (rx_bytes >= 0),
    tx_bytes integer not null default 0 check (tx_bytes >= 0),
    updated_at integer not null,
    check (machine_a_id < machine_b_id),
    unique (machine_a_id, machine_b_id)
) strict;

create index mesh_links_pool on mesh_links (pool_id);

-- Time series. A retention job deletes old rows by recorded_at.
create table machine_metrics (
    machine_id integer not null references machines (id) on delete restrict,
    recorded_at integer not null,
    cpu_pct real check (cpu_pct between 0 and 100),
    load_1m real check (load_1m >= 0),
    mem_used_bytes integer check (mem_used_bytes >= 0),
    disk_used_bytes integer check (disk_used_bytes >= 0),
    temp_c real,
    primary key (machine_id, recorded_at)
) strict, without rowid;

create index machine_metrics_recorded on machine_metrics (recorded_at);

create table agent_connections (
    id integer primary key,
    machine_id integer not null references machines (id) on delete restrict,
    agent_version text,
    remote_addr text,
    connected_at integer not null,
    disconnected_at integer,
    disconnect_reason text check (
        disconnect_reason in ('agent_stopped', 'network_lost', 'server_restart', 'replaced', 'removed')
    )
) strict;

create index agent_connections_machine on agent_connections (machine_id);

create table ping_runs (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    -- Null = sent from the control plane.
    from_machine_id integer references machines (id) on delete restrict,
    to_machine_id integer not null references machines (id) on delete restrict,
    requested_by integer not null references users (id) on delete restrict,
    sent integer not null check (sent >= 0),
    received integer not null check (received between 0 and sent),
    avg_ms real check (avg_ms >= 0),
    created_at integer not null
) strict;

create index ping_runs_to on ping_runs (to_machine_id);

create table terminal_sessions (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    machine_id integer not null references machines (id) on delete restrict,
    user_id integer not null references users (id) on delete restrict,
    unix_user text not null check (length(unix_user) between 1 and 32),
    started_at integer not null,
    ended_at integer,
    end_reason text check (end_reason in ('closed', 'idle_timeout', 'disconnected', 'machine_offline'))
) strict;

create index terminal_sessions_machine on terminal_sessions (machine_id);
