-- intf's schema on SQLite, as the legacy sqlx migrations (database/legacy/sqlite) left it
-- at 20261204000200. Run once, by database/migrations/0001_01_01_000000_create_intf_schema.rs,
-- on a new database. Squashed, not edited: change the schema with a new migration instead.

CREATE TABLE organization_members (
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    user_id INTEGER NOT NULL,
    role TEXT NOT NULL,
    PRIMARY KEY (organization_id, user_id)
);

CREATE TABLE team_members (
    team_id INTEGER NOT NULL REFERENCES teams (id),
    user_id INTEGER NOT NULL,
    role TEXT NOT NULL,
    PRIMARY KEY (team_id, user_id)
);

CREATE TABLE backup_codes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    -- SHA-256 of the code; the codes themselves are shown once.
    code_hash BLOB NOT NULL,
    used_at INTEGER
);

CREATE TABLE machine_facts (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    arch TEXT CHECK (arch IN ('x86_64', 'aarch64', 'armv7')),
    os TEXT,
    kernel TEXT,
    agent_version TEXT,
    cpu_cores INTEGER CHECK (cpu_cores > 0),
    memory_bytes INTEGER CHECK (memory_bytes >= 0),
    disk_bytes INTEGER CHECK (disk_bytes >= 0),
    reported_at INTEGER NOT NULL
, terminal_users TEXT NOT NULL DEFAULT '[]'
    CHECK (JSON_VALID(terminal_users) AND JSON_TYPE(terminal_users) = 'array'), booted_at INTEGER) STRICT;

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

CREATE TABLE alert_rule_channels (
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    alert_channel_id INTEGER NOT NULL REFERENCES alert_channels (id) ON DELETE RESTRICT,
    PRIMARY KEY (alert_rule_id, alert_channel_id)
) STRICT;

CREATE TABLE log_lines (
    id INTEGER PRIMARY KEY,
    log_source_id INTEGER NOT NULL REFERENCES log_sources (id) ON DELETE RESTRICT,
    logged_at INTEGER NOT NULL,
    level TEXT NOT NULL CHECK (level IN ('debug', 'info', 'notice', 'warning', 'error', 'critical')),
    message TEXT NOT NULL
) STRICT;

CREATE VIRTUAL TABLE log_lines_fts USING fts5 (message, content = 'log_lines', content_rowid = 'id');

CREATE TABLE "users" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    name TEXT,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash TEXT,
    remember_token TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')),
    email_verified_at INTEGER,
    current_team_id BIGINT,
    password_changed_at INTEGER
);

CREATE TABLE "api_tokens" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    user_id INTEGER NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')),
    scopes TEXT NOT NULL DEFAULT '[]',
    last_used_at INTEGER
);

CREATE TABLE "password_resets" (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    token_hash TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE "email_verifications" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    email TEXT NOT NULL COLLATE NOCASE,
    token_hash BLOB NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    verified_at INTEGER,
    created_at TEXT NOT NULL
);

CREATE TABLE "organizations" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    name TEXT NOT NULL
);

CREATE TABLE "teams" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    organization_id INTEGER REFERENCES organizations (id),
    name TEXT NOT NULL,
    mesh_range TEXT NOT NULL DEFAULT '10.80.0.0/16',
    UNIQUE (organization_id, name)
);

CREATE TABLE "team_invitations" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    scope TEXT NOT NULL,
    scope_id INTEGER NOT NULL,
    email TEXT NOT NULL,
    role TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    invited_by INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE TABLE "totp_secrets" (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    secret_encrypted BLOB NOT NULL,
    confirmed_at INTEGER,
    last_used_step INTEGER,
    created_at TEXT NOT NULL
);

CREATE TABLE "trusted_devices" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    user_id INTEGER NOT NULL REFERENCES users (id),
    token_hash BLOB NOT NULL UNIQUE,
    user_agent TEXT,
    ip TEXT,
    expires_at INTEGER NOT NULL,
    last_used_at INTEGER,
    created_at TEXT NOT NULL
);

CREATE TABLE "passkeys" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    public_id TEXT NOT NULL UNIQUE CHECK (LENGTH(public_id) = 36),
    user_id INTEGER NOT NULL REFERENCES users (id),
    name TEXT NOT NULL,
    credential_id BLOB NOT NULL UNIQUE,
    user_handle TEXT NOT NULL CHECK (LENGTH(user_handle) = 36),
    credential TEXT NOT NULL,
    last_used_at INTEGER,
    created_at TEXT NOT NULL
);

CREATE TABLE "social_accounts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    provider TEXT NOT NULL,
    provider_id TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', 'now')),
    email TEXT,
    username TEXT,
    avatar_url TEXT,
    last_used_at INTEGER,
    UNIQUE (provider, provider_id)
);

CREATE TABLE "pools" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    team_id INTEGER NOT NULL REFERENCES teams (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    slug TEXT NOT NULL CHECK (LENGTH(slug) BETWEEN 1 AND 63),
    description TEXT,
    mesh_cidr TEXT NOT NULL,
    wg_port INTEGER NOT NULL DEFAULT 51820 CHECK (wg_port BETWEEN 1 AND 65535),
    keepalive_secs INTEGER NOT NULL DEFAULT 25 CHECK (keepalive_secs BETWEEN 1 AND 3600),
    hub_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    keys_rotated_at INTEGER,
    created_at TEXT NOT NULL,
    deleted_at INTEGER,
    access_mode TEXT NOT NULL DEFAULT 'allow_all' CHECK (access_mode IN ('allow_all', 'default_deny')),
    log_retention_days INTEGER NOT NULL DEFAULT 7 CHECK (log_retention_days BETWEEN 1 AND 365)
) STRICT;

CREATE TABLE "machines" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    kind TEXT NOT NULL CHECK (kind IN ('linux', 'mac', 'raspberry_pi')),
    status TEXT NOT NULL DEFAULT 'joining'
        CHECK (status IN ('joining', 'online', 'offline', 'join_failed', 'removed')),
    note TEXT,
    location TEXT,
    mesh_ip TEXT NOT NULL,
    wg_public_key TEXT NOT NULL UNIQUE,
    joined_at INTEGER,
    removed_at INTEGER,
    created_by INTEGER REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    agent_secret_hash BLOB CHECK (agent_secret_hash IS NULL OR LENGTH(agent_secret_hash) = 32),
    maintenance_since INTEGER,
    maintenance_until INTEGER,
    maintenance_note TEXT CHECK (LENGTH(maintenance_note) <= 200),
    isolated INTEGER NOT NULL DEFAULT 0 CHECK (isolated IN (0, 1))
) STRICT;

CREATE TABLE "machine_presence" (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    wg_endpoint TEXT,
    public_ip TEXT,
    behind_nat INTEGER NOT NULL DEFAULT 1 CHECK (behind_nat IN (0, 1)),
    last_handshake_at INTEGER,
    last_seen_at INTEGER,
    updated_at TEXT NOT NULL,
    offline_since INTEGER
) STRICT;

CREATE TABLE "join_tokens" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 100),
    prefix TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE CHECK (LENGTH(token_hash) = 32),
    kind TEXT NOT NULL DEFAULT 'single_use' CHECK (kind IN ('single_use', 'reusable')),
    max_uses INTEGER NOT NULL DEFAULT 1 CHECK (max_uses >= 1 AND (kind = 'reusable' OR max_uses = 1)),
    use_count INTEGER NOT NULL DEFAULT 0 CHECK (use_count BETWEEN 0 AND max_uses),
    default_labels TEXT NOT NULL DEFAULT '[]' CHECK (JSON_VALID(default_labels) AND JSON_TYPE(default_labels) = 'array'),
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL
) STRICT;

CREATE TABLE "join_attempts" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    join_token_id INTEGER NOT NULL REFERENCES join_tokens (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    source_ip TEXT,
    steps TEXT NOT NULL CHECK (JSON_VALID(steps) AND JSON_TYPE(steps) = 'array'),
    last_error TEXT CHECK (last_error IS NULL OR JSON_VALID(last_error)),
    created_at TEXT NOT NULL
) STRICT;

CREATE TABLE "mesh_links" (
    id INTEGER PRIMARY KEY,
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    machine_a_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    machine_b_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    path TEXT NOT NULL CHECK (path IN ('via_hub', 'direct', 'relayed')),
    last_handshake_at INTEGER,
    latency_ms REAL CHECK (latency_ms >= 0),
    rx_bytes INTEGER NOT NULL DEFAULT 0 CHECK (rx_bytes >= 0),
    tx_bytes INTEGER NOT NULL DEFAULT 0 CHECK (tx_bytes >= 0),
    updated_at TEXT NOT NULL,
    CHECK (machine_a_id < machine_b_id),
    UNIQUE (machine_a_id, machine_b_id)
) STRICT;

CREATE TABLE "ping_runs" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    from_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    to_machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    requested_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    sent INTEGER NOT NULL CHECK (sent >= 0),
    received INTEGER NOT NULL CHECK (received BETWEEN 0 AND sent),
    avg_ms REAL CHECK (avg_ms >= 0),
    created_at TEXT NOT NULL,
    replies TEXT CHECK (replies IS NULL OR JSON_VALID(replies))
) STRICT;

CREATE TABLE "terminal_sessions" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    unix_user TEXT NOT NULL CHECK (LENGTH(unix_user) BETWEEN 1 AND 32),
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    end_reason TEXT CHECK (end_reason IN ('closed', 'idle_timeout', 'disconnected', 'machine_offline'))
) STRICT;

CREATE TABLE "activity_events" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    team_id INTEGER NOT NULL REFERENCES teams (id) ON DELETE RESTRICT,
    pool_id INTEGER REFERENCES pools (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('user', 'agent', 'system')),
    actor_user_id INTEGER REFERENCES users (id) ON DELETE RESTRICT,
    action TEXT NOT NULL,
    data TEXT NOT NULL DEFAULT '{}' CHECK (JSON_VALID(data) AND JSON_TYPE(data) = 'object'),
    ip TEXT,
    created_at TEXT NOT NULL,
    CHECK ((actor_kind = 'user') = (actor_user_id IS NOT NULL)),
    CHECK (actor_kind <> 'agent' OR machine_id IS NOT NULL)
) STRICT;

CREATE TABLE "notifications" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    activity_event_id INTEGER REFERENCES activity_events (id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    body TEXT,
    link TEXT,
    read_at INTEGER,
    created_at TEXT NOT NULL,
    tone TEXT NOT NULL DEFAULT 'ink' CHECK (tone IN ('ink', 'ok', 'warn', 'danger'))
) STRICT;

CREATE TABLE "instance_settings" (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (JSON_VALID(value)),
    updated_at TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE "access_rules" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 63),
    from_kind TEXT NOT NULL CHECK (from_kind IN ('any_machine', 'machine', 'label')),
    from_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    from_label TEXT CHECK (LENGTH(from_label) BETWEEN 1 AND 63),
    to_kind TEXT NOT NULL CHECK (to_kind IN ('any_machine', 'machine', 'label')),
    to_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    to_label TEXT CHECK (LENGTH(to_label) BETWEEN 1 AND 63),
    protocol TEXT NOT NULL CHECK (protocol IN ('tcp', 'udp', 'icmp', 'any')),
    ports TEXT NOT NULL DEFAULT '[]' CHECK (JSON_VALID(ports) AND JSON_TYPE(ports) = 'array'),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK ((from_kind = 'machine') = (from_machine_id IS NOT NULL)),
    CHECK ((from_kind = 'label') = (from_label IS NOT NULL)),
    CHECK ((to_kind = 'machine') = (to_machine_id IS NOT NULL)),
    CHECK ((to_kind = 'label') = (to_label IS NOT NULL))
) STRICT;

CREATE TABLE "firewall_states" (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    rules_version INTEGER NOT NULL,
    applied_at INTEGER,
    error TEXT,
    dropped_packets INTEGER NOT NULL DEFAULT 0 CHECK (dropped_packets >= 0),
    updated_at TEXT NOT NULL
) STRICT;

CREATE TABLE "alert_channels" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('email', 'discord', 'slack', 'ntfy', 'webhook')),
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 100),
    config BLOB NOT NULL,
    last_sent_at INTEGER,
    last_failed_at INTEGER,
    last_error TEXT,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE TABLE "alert_rules" (
    id INTEGER PRIMARY KEY,
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('machine_offline', 'machine_online', 'hub_unreachable', 'cpu_high',
        'memory_high', 'disk_high', 'link_down', 'join_failed', 'firewall_failed', 'agent_outdated',
        'machine_joined')),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    threshold_pct REAL CHECK (threshold_pct > 0 AND threshold_pct <= 100),
    for_secs INTEGER NOT NULL DEFAULT 0 CHECK (for_secs BETWEEN 0 AND 86400),
    updated_at TEXT NOT NULL,
    UNIQUE (pool_id, kind)
) STRICT;

CREATE TABLE "alert_deliveries" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    alert_channel_id INTEGER NOT NULL REFERENCES alert_channels (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    activity_event_id INTEGER REFERENCES activity_events (id) ON DELETE RESTRICT,
    event TEXT NOT NULL CHECK (event IN ('opened', 'closed', 'test')),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    link TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sending', 'sent', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at INTEGER NOT NULL,
    claimed_until INTEGER,
    last_error TEXT,
    created_at TEXT NOT NULL,
    sent_at INTEGER
) STRICT;

CREATE TABLE "log_sources" (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('journald_unit', 'file')),
    target TEXT NOT NULL CHECK (LENGTH(target) BETWEEN 1 AND 255),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    dropped_lines INTEGER NOT NULL DEFAULT 0 CHECK (dropped_lines >= 0),
    error TEXT,
    created_at TEXT NOT NULL,
    UNIQUE (machine_id, kind, target)
) STRICT;

CREATE TABLE "sessions" (
    id VARCHAR NOT NULL PRIMARY KEY,
    user_id INTEGER,
    ip_address VARCHAR,
    user_agent TEXT,
    payload TEXT NOT NULL,
    last_activity DATETIME NOT NULL
);

CREATE TABLE "known_devices" (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    device TEXT NOT NULL CHECK (LENGTH(device) BETWEEN 1 AND 100),
    first_seen_at INTEGER NOT NULL,
    UNIQUE (user_id, device)
) STRICT;

CREATE TABLE "machine_labels" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    label TEXT NOT NULL CHECK (LENGTH(label) BETWEEN 1 AND 63),
    UNIQUE (machine_id, label)
) STRICT;

CREATE TABLE "alert_states" (
    id INTEGER PRIMARY KEY,
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    opened_at INTEGER NOT NULL,
    closed_at INTEGER,
    UNIQUE (alert_rule_id, machine_id, opened_at)
) STRICT;

CREATE TABLE "agent_rollouts" (
    id INTEGER PRIMARY KEY,
    version TEXT NOT NULL CHECK (LENGTH(version) BETWEEN 1 AND 64),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'updating', 'done', 'rolled_back', 'failed')),
    position INTEGER NOT NULL,
    started_at INTEGER,
    finished_at INTEGER,
    error TEXT,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    UNIQUE (version, machine_id)
) STRICT;

CREATE TABLE "machine_metrics" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    recorded_at INTEGER NOT NULL,
    cpu_pct REAL CHECK (cpu_pct BETWEEN 0 AND 100),
    load_1m REAL CHECK (load_1m >= 0),
    mem_used_bytes INTEGER CHECK (mem_used_bytes >= 0),
    disk_used_bytes INTEGER CHECK (disk_used_bytes >= 0),
    temp_c REAL,
    swap_used_bytes INTEGER,
    net_rx_bytes INTEGER CHECK (net_rx_bytes >= 0),
    net_tx_bytes INTEGER CHECK (net_tx_bytes >= 0),
    UNIQUE (machine_id, recorded_at)
) STRICT;

CREATE TABLE "metric_rollups" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    size TEXT NOT NULL CHECK (size IN ('minute', 'hour')),
    -- Start of the minute or hour, unix seconds.
    bucket_at INTEGER NOT NULL,
    cpu_avg REAL,
    cpu_max REAL,
    mem_used_avg INTEGER,
    disk_used_max INTEGER,
    -- Bytes moved during the bucket.
    net_rx_bytes INTEGER,
    net_tx_bytes INTEGER,
    UNIQUE (machine_id, size, bucket_at)
) STRICT;

CREATE INDEX organization_members_user ON organization_members (user_id);

CREATE INDEX team_members_user ON team_members (user_id);

CREATE INDEX backup_codes_user ON backup_codes (user_id);

CREATE INDEX agent_connections_machine ON agent_connections (machine_id);

CREATE INDEX log_lines_source ON log_lines (log_source_id, logged_at);

CREATE INDEX email_verifications_user ON email_verifications (user_id);

CREATE INDEX team_invitations_scope ON team_invitations (scope, scope_id);

CREATE INDEX trusted_devices_user ON trusted_devices (user_id);

CREATE INDEX passkeys_user ON passkeys (user_id);

CREATE INDEX social_accounts_user_id ON social_accounts (user_id);

CREATE UNIQUE INDEX pools_team_slug ON pools (team_id, slug) WHERE deleted_at IS NULL;

CREATE UNIQUE INDEX machines_pool_name ON machines (pool_id, name) WHERE removed_at IS NULL;

CREATE UNIQUE INDEX machines_pool_ip ON machines (pool_id, mesh_ip) WHERE removed_at IS NULL;

CREATE INDEX machines_status ON machines (status);

CREATE UNIQUE INDEX machines_agent_secret ON machines (agent_secret_hash) WHERE agent_secret_hash IS NOT NULL;

CREATE INDEX join_tokens_pool ON join_tokens (pool_id);

CREATE INDEX join_attempts_token ON join_attempts (join_token_id);

CREATE INDEX join_attempts_machine ON join_attempts (machine_id);

CREATE INDEX mesh_links_pool ON mesh_links (pool_id);

CREATE INDEX ping_runs_to ON ping_runs (to_machine_id);

CREATE INDEX terminal_sessions_machine ON terminal_sessions (machine_id);

CREATE INDEX activity_events_team ON activity_events (team_id, created_at);

CREATE INDEX activity_events_machine ON activity_events (machine_id, created_at);

CREATE INDEX notifications_user ON notifications (user_id, read_at);

CREATE INDEX access_rules_pool ON access_rules (pool_id);

CREATE INDEX alert_channels_pool ON alert_channels (pool_id);

CREATE INDEX alert_deliveries_due ON alert_deliveries (status, next_attempt_at);

CREATE INDEX alert_deliveries_event ON alert_deliveries (activity_event_id);

CREATE INDEX alert_deliveries_channel ON alert_deliveries (alert_channel_id, created_at);

CREATE INDEX sessions_user_id_index ON sessions (user_id);

CREATE INDEX sessions_last_activity_index ON sessions (last_activity);

CREATE INDEX machine_labels_label ON machine_labels (label);

CREATE UNIQUE INDEX alert_states_open ON alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL;

CREATE INDEX agent_rollouts_status ON agent_rollouts (status);

CREATE INDEX machine_metrics_recorded ON machine_metrics (recorded_at);

CREATE INDEX metric_rollups_bucket ON metric_rollups (size, bucket_at);

CREATE TRIGGER log_lines_fts_insert AFTER INSERT ON log_lines BEGIN
    INSERT INTO log_lines_fts (rowid, message) VALUES (new.id, new.message);
END;

CREATE TRIGGER log_lines_fts_delete AFTER DELETE ON log_lines BEGIN
    INSERT INTO log_lines_fts (log_lines_fts, rowid, message) VALUES ('delete', old.id, old.message);
END;
