-- no-transaction
-- intf: Laravel's conventions (docs/models-plan.md, Decisions 2026-12-03).
--   * Uuids are text, hyphenated lowercase (`0193b7c2-…`, 36 characters), as Laravel binds and
--     reads them on SQLite; they were 16-byte BLOBs.
--   * `created_at` and `updated_at` hold Laravel's SQLite timestamp text,
--     `2026-12-03T10:00:00+00:00` (UTC; Laravel adds `.fff`/`.ffffff` for fractions). They were
--     unix seconds, or `CURRENT_TIMESTAMP` text on the toolkit's tables. Other times stay unix seconds.
-- SQLite can't change a column's type, so each table is rebuilt (new table, copy, drop, rename,
-- indexes), keeping its columns, checks, keys and rows. Foreign keys must be off while a parent
-- table is dropped, and that pragma does nothing inside a transaction: hence no-transaction,
-- with our own BEGIN/COMMIT. A failed statement leaves the transaction to be rolled back.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE sessions_new (
    id TEXT PRIMARY KEY,
    data BLOB NOT NULL,
    expires_at INTEGER NOT NULL,
    user_id INTEGER,
    public_id TEXT CHECK (LENGTH(public_id) = 36),
    user_agent TEXT,
    ip TEXT,
    last_seen_at INTEGER
);
INSERT INTO sessions_new (id, data, expires_at, user_id, public_id, user_agent, ip, last_seen_at)
SELECT
    id,
    data,
    expires_at,
    user_id,
    CASE WHEN TYPEOF(public_id) = 'blob' THEN LOWER(SUBSTR(HEX(public_id), 1, 8) || '-' || SUBSTR(HEX(public_id), 9, 4) || '-' || SUBSTR(HEX(public_id), 13, 4) || '-' || SUBSTR(HEX(public_id), 17, 4) || '-' || SUBSTR(HEX(public_id), 21)) ELSE public_id END,
    user_agent,
    ip,
    last_seen_at
FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_expires_at ON sessions (expires_at);
CREATE INDEX sessions_user_id ON sessions (user_id);

CREATE TABLE users_new (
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
INSERT INTO users_new (id, uuid, name, email, password_hash, remember_token, created_at, email_verified_at, current_team_id, password_changed_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    name,
    email,
    password_hash,
    remember_token,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    email_verified_at,
    current_team_id,
    password_changed_at
FROM users;
DELETE FROM sqlite_sequence WHERE name = 'users_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'users_new', seq FROM sqlite_sequence WHERE name = 'users';
DROP TABLE users;
ALTER TABLE users_new RENAME TO users;

CREATE TABLE api_tokens_new (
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
INSERT INTO api_tokens_new (id, uuid, user_id, name, token_hash, expires_at, created_at, scopes, last_used_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    user_id,
    name,
    token_hash,
    expires_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    scopes,
    last_used_at
FROM api_tokens;
DELETE FROM sqlite_sequence WHERE name = 'api_tokens_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'api_tokens_new', seq FROM sqlite_sequence WHERE name = 'api_tokens';
DROP TABLE api_tokens;
ALTER TABLE api_tokens_new RENAME TO api_tokens;

CREATE TABLE password_resets_new (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    token_hash TEXT NOT NULL,
    created_at TEXT NOT NULL
);
INSERT INTO password_resets_new (user_id, token_hash, created_at)
SELECT
    user_id,
    token_hash,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM password_resets;
DROP TABLE password_resets;
ALTER TABLE password_resets_new RENAME TO password_resets;

CREATE TABLE email_verifications_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id),
    email TEXT NOT NULL COLLATE NOCASE,
    token_hash BLOB NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    verified_at INTEGER,
    created_at TEXT NOT NULL
);
INSERT INTO email_verifications_new (id, user_id, email, token_hash, expires_at, verified_at, created_at)
SELECT
    id,
    user_id,
    email,
    token_hash,
    expires_at,
    verified_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM email_verifications;
DELETE FROM sqlite_sequence WHERE name = 'email_verifications_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'email_verifications_new', seq FROM sqlite_sequence WHERE name = 'email_verifications';
DROP TABLE email_verifications;
ALTER TABLE email_verifications_new RENAME TO email_verifications;
CREATE INDEX email_verifications_user ON email_verifications (user_id);

CREATE TABLE organizations_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    name TEXT NOT NULL
);
INSERT INTO organizations_new (id, uuid, name)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    name
FROM organizations;
DELETE FROM sqlite_sequence WHERE name = 'organizations_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'organizations_new', seq FROM sqlite_sequence WHERE name = 'organizations';
DROP TABLE organizations;
ALTER TABLE organizations_new RENAME TO organizations;

CREATE TABLE teams_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    organization_id INTEGER REFERENCES organizations (id),
    name TEXT NOT NULL,
    mesh_range TEXT NOT NULL DEFAULT '10.80.0.0/16',
    UNIQUE (organization_id, name)
);
INSERT INTO teams_new (id, uuid, organization_id, name, mesh_range)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    organization_id,
    name,
    mesh_range
FROM teams;
DELETE FROM sqlite_sequence WHERE name = 'teams_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'teams_new', seq FROM sqlite_sequence WHERE name = 'teams';
DROP TABLE teams;
ALTER TABLE teams_new RENAME TO teams;

CREATE TABLE team_invitations_new (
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
INSERT INTO team_invitations_new (id, uuid, scope, scope_id, email, role, token_hash, invited_by, expires_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    scope,
    scope_id,
    email,
    role,
    token_hash,
    invited_by,
    expires_at
FROM team_invitations;
DELETE FROM sqlite_sequence WHERE name = 'team_invitations_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'team_invitations_new', seq FROM sqlite_sequence WHERE name = 'team_invitations';
DROP TABLE team_invitations;
ALTER TABLE team_invitations_new RENAME TO team_invitations;
CREATE INDEX team_invitations_scope ON team_invitations (scope, scope_id);

CREATE TABLE totp_secrets_new (
    user_id INTEGER PRIMARY KEY REFERENCES users (id),
    secret_encrypted BLOB NOT NULL,
    confirmed_at INTEGER,
    last_used_step INTEGER,
    created_at TEXT NOT NULL
);
INSERT INTO totp_secrets_new (user_id, secret_encrypted, confirmed_at, last_used_step, created_at)
SELECT
    user_id,
    secret_encrypted,
    confirmed_at,
    last_used_step,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM totp_secrets;
DROP TABLE totp_secrets;
ALTER TABLE totp_secrets_new RENAME TO totp_secrets;

CREATE TABLE trusted_devices_new (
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
INSERT INTO trusted_devices_new (id, uuid, user_id, token_hash, user_agent, ip, expires_at, last_used_at, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    user_id,
    token_hash,
    user_agent,
    ip,
    expires_at,
    last_used_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM trusted_devices;
DELETE FROM sqlite_sequence WHERE name = 'trusted_devices_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'trusted_devices_new', seq FROM sqlite_sequence WHERE name = 'trusted_devices';
DROP TABLE trusted_devices;
ALTER TABLE trusted_devices_new RENAME TO trusted_devices;
CREATE INDEX trusted_devices_user ON trusted_devices (user_id);

CREATE TABLE passkeys_new (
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
INSERT INTO passkeys_new (id, public_id, user_id, name, credential_id, user_handle, credential, last_used_at, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(public_id) = 'blob' THEN LOWER(SUBSTR(HEX(public_id), 1, 8) || '-' || SUBSTR(HEX(public_id), 9, 4) || '-' || SUBSTR(HEX(public_id), 13, 4) || '-' || SUBSTR(HEX(public_id), 17, 4) || '-' || SUBSTR(HEX(public_id), 21)) ELSE public_id END,
    user_id,
    name,
    credential_id,
    CASE WHEN TYPEOF(user_handle) = 'blob' THEN LOWER(SUBSTR(HEX(user_handle), 1, 8) || '-' || SUBSTR(HEX(user_handle), 9, 4) || '-' || SUBSTR(HEX(user_handle), 13, 4) || '-' || SUBSTR(HEX(user_handle), 17, 4) || '-' || SUBSTR(HEX(user_handle), 21)) ELSE user_handle END,
    credential,
    last_used_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM passkeys;
DELETE FROM sqlite_sequence WHERE name = 'passkeys_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'passkeys_new', seq FROM sqlite_sequence WHERE name = 'passkeys';
DROP TABLE passkeys;
ALTER TABLE passkeys_new RENAME TO passkeys;
CREATE INDEX passkeys_user ON passkeys (user_id);

CREATE TABLE social_accounts_new (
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
INSERT INTO social_accounts_new (id, user_id, provider, provider_id, created_at, email, username, avatar_url, last_used_at)
SELECT
    id,
    user_id,
    provider,
    provider_id,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    email,
    username,
    avatar_url,
    last_used_at
FROM social_accounts;
DELETE FROM sqlite_sequence WHERE name = 'social_accounts_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'social_accounts_new', seq FROM sqlite_sequence WHERE name = 'social_accounts';
DROP TABLE social_accounts;
ALTER TABLE social_accounts_new RENAME TO social_accounts;
CREATE INDEX social_accounts_user_id ON social_accounts (user_id);

CREATE TABLE pools_new (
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
INSERT INTO pools_new (id, uuid, team_id, name, slug, description, mesh_cidr, wg_port, keepalive_secs, hub_machine_id, keys_rotated_at, created_at, deleted_at, access_mode, log_retention_days)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    team_id,
    name,
    slug,
    description,
    mesh_cidr,
    wg_port,
    keepalive_secs,
    hub_machine_id,
    keys_rotated_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    deleted_at,
    access_mode,
    log_retention_days
FROM pools;
DROP TABLE pools;
ALTER TABLE pools_new RENAME TO pools;
CREATE UNIQUE INDEX pools_team_slug ON pools (team_id, slug) WHERE deleted_at IS NULL;

CREATE TABLE machines_new (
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
INSERT INTO machines_new (id, uuid, pool_id, name, kind, status, note, location, mesh_ip, wg_public_key, joined_at, removed_at, created_by, created_at, agent_secret_hash, maintenance_since, maintenance_until, maintenance_note, isolated)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    pool_id,
    name,
    kind,
    status,
    note,
    location,
    mesh_ip,
    wg_public_key,
    joined_at,
    removed_at,
    created_by,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    agent_secret_hash,
    maintenance_since,
    maintenance_until,
    maintenance_note,
    isolated
FROM machines;
DROP TABLE machines;
ALTER TABLE machines_new RENAME TO machines;
CREATE UNIQUE INDEX machines_pool_name ON machines (pool_id, name) WHERE removed_at IS NULL;
CREATE UNIQUE INDEX machines_pool_ip ON machines (pool_id, mesh_ip) WHERE removed_at IS NULL;
CREATE INDEX machines_status ON machines (status);
CREATE UNIQUE INDEX machines_agent_secret ON machines (agent_secret_hash) WHERE agent_secret_hash IS NOT NULL;

CREATE TABLE machine_presence_new (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    wg_endpoint TEXT,
    public_ip TEXT,
    behind_nat INTEGER NOT NULL DEFAULT 1 CHECK (behind_nat IN (0, 1)),
    last_handshake_at INTEGER,
    last_seen_at INTEGER,
    updated_at TEXT NOT NULL,
    offline_since INTEGER
) STRICT;
INSERT INTO machine_presence_new (machine_id, wg_endpoint, public_ip, behind_nat, last_handshake_at, last_seen_at, updated_at, offline_since)
SELECT
    machine_id,
    wg_endpoint,
    public_ip,
    behind_nat,
    last_handshake_at,
    last_seen_at,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END,
    offline_since
FROM machine_presence;
DROP TABLE machine_presence;
ALTER TABLE machine_presence_new RENAME TO machine_presence;

CREATE TABLE join_tokens_new (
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
INSERT INTO join_tokens_new (id, uuid, pool_id, name, prefix, token_hash, kind, max_uses, use_count, default_labels, expires_at, revoked_at, created_by, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    pool_id,
    name,
    prefix,
    token_hash,
    kind,
    max_uses,
    use_count,
    default_labels,
    expires_at,
    revoked_at,
    created_by,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM join_tokens;
DROP TABLE join_tokens;
ALTER TABLE join_tokens_new RENAME TO join_tokens;
CREATE INDEX join_tokens_pool ON join_tokens (pool_id);

CREATE TABLE join_attempts_new (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    join_token_id INTEGER NOT NULL REFERENCES join_tokens (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    source_ip TEXT,
    steps TEXT NOT NULL CHECK (JSON_VALID(steps) AND JSON_TYPE(steps) = 'array'),
    last_error TEXT CHECK (last_error IS NULL OR JSON_VALID(last_error)),
    created_at TEXT NOT NULL
) STRICT;
INSERT INTO join_attempts_new (id, uuid, join_token_id, machine_id, source_ip, steps, last_error, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    join_token_id,
    machine_id,
    source_ip,
    steps,
    last_error,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM join_attempts;
DROP TABLE join_attempts;
ALTER TABLE join_attempts_new RENAME TO join_attempts;
CREATE INDEX join_attempts_token ON join_attempts (join_token_id);
CREATE INDEX join_attempts_machine ON join_attempts (machine_id);

CREATE TABLE mesh_links_new (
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
INSERT INTO mesh_links_new (id, pool_id, machine_a_id, machine_b_id, path, last_handshake_at, latency_ms, rx_bytes, tx_bytes, updated_at)
SELECT
    id,
    pool_id,
    machine_a_id,
    machine_b_id,
    path,
    last_handshake_at,
    latency_ms,
    rx_bytes,
    tx_bytes,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END
FROM mesh_links;
DROP TABLE mesh_links;
ALTER TABLE mesh_links_new RENAME TO mesh_links;
CREATE INDEX mesh_links_pool ON mesh_links (pool_id);

CREATE TABLE ping_runs_new (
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
INSERT INTO ping_runs_new (id, uuid, from_machine_id, to_machine_id, requested_by, sent, received, avg_ms, created_at, replies)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    from_machine_id,
    to_machine_id,
    requested_by,
    sent,
    received,
    avg_ms,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    replies
FROM ping_runs;
DROP TABLE ping_runs;
ALTER TABLE ping_runs_new RENAME TO ping_runs;
CREATE INDEX ping_runs_to ON ping_runs (to_machine_id);

CREATE TABLE terminal_sessions_new (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE CHECK (LENGTH(uuid) = 36),
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    unix_user TEXT NOT NULL CHECK (LENGTH(unix_user) BETWEEN 1 AND 32),
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    end_reason TEXT CHECK (end_reason IN ('closed', 'idle_timeout', 'disconnected', 'machine_offline'))
) STRICT;
INSERT INTO terminal_sessions_new (id, uuid, machine_id, user_id, unix_user, started_at, ended_at, end_reason)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    machine_id,
    user_id,
    unix_user,
    started_at,
    ended_at,
    end_reason
FROM terminal_sessions;
DROP TABLE terminal_sessions;
ALTER TABLE terminal_sessions_new RENAME TO terminal_sessions;
CREATE INDEX terminal_sessions_machine ON terminal_sessions (machine_id);

CREATE TABLE activity_events_new (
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
INSERT INTO activity_events_new (id, uuid, team_id, pool_id, machine_id, actor_kind, actor_user_id, action, data, ip, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    team_id,
    pool_id,
    machine_id,
    actor_kind,
    actor_user_id,
    action,
    data,
    ip,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM activity_events;
DROP TABLE activity_events;
ALTER TABLE activity_events_new RENAME TO activity_events;
CREATE INDEX activity_events_team ON activity_events (team_id, created_at);
CREATE INDEX activity_events_machine ON activity_events (machine_id, created_at);

CREATE TABLE notifications_new (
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
INSERT INTO notifications_new (id, uuid, user_id, activity_event_id, title, body, link, read_at, created_at, tone)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    user_id,
    activity_event_id,
    title,
    body,
    link,
    read_at,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    tone
FROM notifications;
DROP TABLE notifications;
ALTER TABLE notifications_new RENAME TO notifications;
CREATE INDEX notifications_user ON notifications (user_id, read_at);

CREATE TABLE instance_settings_new (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (JSON_VALID(value)),
    updated_at TEXT NOT NULL
) STRICT, WITHOUT ROWID;
INSERT INTO instance_settings_new (key, value, updated_at)
SELECT
    key,
    value,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END
FROM instance_settings;
DROP TABLE instance_settings;
ALTER TABLE instance_settings_new RENAME TO instance_settings;

CREATE TABLE access_rules_new (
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
INSERT INTO access_rules_new (id, uuid, pool_id, name, from_kind, from_machine_id, from_label, to_kind, to_machine_id, to_label, protocol, ports, enabled, created_by, created_at, updated_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    pool_id,
    name,
    from_kind,
    from_machine_id,
    from_label,
    to_kind,
    to_machine_id,
    to_label,
    protocol,
    ports,
    enabled,
    created_by,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END
FROM access_rules;
DROP TABLE access_rules;
ALTER TABLE access_rules_new RENAME TO access_rules;
CREATE INDEX access_rules_pool ON access_rules (pool_id);

CREATE TABLE firewall_states_new (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE RESTRICT,
    rules_version INTEGER NOT NULL,
    applied_at INTEGER,
    error TEXT,
    dropped_packets INTEGER NOT NULL DEFAULT 0 CHECK (dropped_packets >= 0),
    updated_at TEXT NOT NULL
) STRICT;
INSERT INTO firewall_states_new (machine_id, rules_version, applied_at, error, dropped_packets, updated_at)
SELECT
    machine_id,
    rules_version,
    applied_at,
    error,
    dropped_packets,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END
FROM firewall_states;
DROP TABLE firewall_states;
ALTER TABLE firewall_states_new RENAME TO firewall_states;

CREATE TABLE alert_channels_new (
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
INSERT INTO alert_channels_new (id, uuid, pool_id, kind, name, config, last_sent_at, last_failed_at, last_error, created_by, created_at, deleted_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    pool_id,
    kind,
    name,
    config,
    last_sent_at,
    last_failed_at,
    last_error,
    created_by,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    deleted_at
FROM alert_channels;
DROP TABLE alert_channels;
ALTER TABLE alert_channels_new RENAME TO alert_channels;
CREATE INDEX alert_channels_pool ON alert_channels (pool_id);

CREATE TABLE alert_rules_new (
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
INSERT INTO alert_rules_new (id, pool_id, kind, enabled, threshold_pct, for_secs, updated_at)
SELECT
    id,
    pool_id,
    kind,
    enabled,
    threshold_pct,
    for_secs,
    CASE WHEN TYPEOF(updated_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', updated_at) END
FROM alert_rules;
DROP TABLE alert_rules;
ALTER TABLE alert_rules_new RENAME TO alert_rules;

CREATE TABLE alert_deliveries_new (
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
INSERT INTO alert_deliveries_new (id, uuid, alert_channel_id, machine_id, activity_event_id, event, title, body, link, status, attempts, next_attempt_at, claimed_until, last_error, created_at, sent_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    alert_channel_id,
    machine_id,
    activity_event_id,
    event,
    title,
    body,
    link,
    status,
    attempts,
    next_attempt_at,
    claimed_until,
    last_error,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END,
    sent_at
FROM alert_deliveries;
DROP TABLE alert_deliveries;
ALTER TABLE alert_deliveries_new RENAME TO alert_deliveries;
CREATE INDEX alert_deliveries_due ON alert_deliveries (status, next_attempt_at);
CREATE INDEX alert_deliveries_event ON alert_deliveries (activity_event_id);
CREATE INDEX alert_deliveries_channel ON alert_deliveries (alert_channel_id, created_at);

CREATE TABLE log_sources_new (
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
INSERT INTO log_sources_new (id, uuid, machine_id, kind, target, enabled, dropped_lines, error, created_at)
SELECT
    id,
    CASE WHEN TYPEOF(uuid) = 'blob' THEN LOWER(SUBSTR(HEX(uuid), 1, 8) || '-' || SUBSTR(HEX(uuid), 9, 4) || '-' || SUBSTR(HEX(uuid), 13, 4) || '-' || SUBSTR(HEX(uuid), 17, 4) || '-' || SUBSTR(HEX(uuid), 21)) ELSE uuid END,
    machine_id,
    kind,
    target,
    enabled,
    dropped_lines,
    error,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM log_sources;
DROP TABLE log_sources;
ALTER TABLE log_sources_new RENAME TO log_sources;

CREATE TABLE agent_rollouts_new (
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
    PRIMARY KEY (version, machine_id)
) STRICT;
INSERT INTO agent_rollouts_new (version, machine_id, status, position, started_at, finished_at, error, created_by, created_at)
SELECT
    version,
    machine_id,
    status,
    position,
    started_at,
    finished_at,
    error,
    created_by,
    CASE WHEN TYPEOF(created_at) = 'integer' THEN STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at, 'unixepoch') ELSE STRFTIME('%Y-%m-%dT%H:%M:%S+00:00', created_at) END
FROM agent_rollouts;
DROP TABLE agent_rollouts;
ALTER TABLE agent_rollouts_new RENAME TO agent_rollouts;
CREATE INDEX agent_rollouts_status ON agent_rollouts (status);

COMMIT;
PRAGMA foreign_keys = ON;
