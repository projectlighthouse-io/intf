-- Pools and machines. Conventions for every intf table:
--   times are unix seconds (integer), uuids are 16-byte blobs made in Rust (v7),
--   enums are text checked here (the Rust enum is the source of truth),
--   foreign keys never cascade, rows are soft-deleted, tables are STRICT.

create table pools (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    team_id integer not null references teams (id) on delete restrict,
    name text not null check (length(name) between 1 and 63),
    -- DNS label: machines are `<machine>.<pool slug>.intf`.
    slug text not null check (length(slug) between 1 and 63),
    description text,
    -- This pool's slice of teams.mesh_range, e.g. 10.80.1.0/24. Live pools in a team
    -- never overlap: checked in code inside the insert transaction.
    mesh_cidr text not null,
    wg_port integer not null default 51820 check (wg_port between 1 and 65535),
    keepalive_secs integer not null default 25 check (keepalive_secs between 1 and 3600),
    -- Must have a public IP. Null until the first machine joins.
    hub_machine_id integer references machines (id) on delete restrict,
    keys_rotated_at integer,
    created_at integer not null,
    deleted_at integer
) strict;

create unique index pools_team_slug on pools (team_id, slug) where deleted_at is null;

create table machines (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    pool_id integer not null references pools (id) on delete restrict,
    -- Also its hostname on the mesh, so slug rules.
    name text not null check (length(name) between 1 and 63),
    kind text not null check (kind in ('linux', 'mac', 'raspberry_pi')),
    status text not null default 'joining'
        check (status in ('joining', 'online', 'offline', 'join_failed', 'removed')),
    note text,
    location text,
    mesh_ip text not null,
    -- The private key never leaves the machine.
    wg_public_key text not null unique,
    joined_at integer,
    removed_at integer,
    created_by integer references users (id) on delete restrict,
    created_at integer not null
) strict;

-- Partial: a removed machine frees its name and IP.
create unique index machines_pool_name on machines (pool_id, name) where removed_at is null;
create unique index machines_pool_ip on machines (pool_id, mesh_ip) where removed_at is null;
create index machines_status on machines (status);

-- Written on every heartbeat: narrow and apart so those writes don't touch `machines`.
-- Created in the same transaction as its machine.
create table machine_presence (
    machine_id integer primary key references machines (id) on delete restrict,
    -- Last seen ip:port, e.g. 81.2.3.4:41641.
    wg_endpoint text,
    -- Null when behind NAT; required to be a hub.
    public_ip text,
    behind_nat integer not null default 1 check (behind_nat in (0, 1)),
    last_handshake_at integer,
    last_seen_at integer,
    updated_at integer not null
) strict;

-- Reported by the agent at connect and when they change.
create table machine_facts (
    machine_id integer primary key references machines (id) on delete restrict,
    arch text check (arch in ('x86_64', 'aarch64', 'armv7')),
    os text,
    kernel text,
    agent_version text,
    cpu_cores integer check (cpu_cores > 0),
    memory_bytes integer check (memory_bytes >= 0),
    disk_bytes integer check (disk_bytes >= 0),
    reported_at integer not null
) strict;

create table machine_labels (
    machine_id integer not null references machines (id) on delete restrict,
    label text not null check (length(label) between 1 and 63),
    primary key (machine_id, label)
) strict, without rowid;

create index machine_labels_label on machine_labels (label);
