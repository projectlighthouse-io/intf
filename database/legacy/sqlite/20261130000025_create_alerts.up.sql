-- intf: alerts. Each pool has rules (what to hear about) and channels (where). A rule
-- opens an alert per machine when its condition starts and closes it when it ends; each
-- opening and closing is queued as one delivery per channel and sent with retries.

-- How a notification is drawn: the dot's colour.
ALTER TABLE notifications ADD COLUMN tone TEXT NOT NULL DEFAULT 'ink'
    CHECK (tone IN ('ink', 'ok', 'warn', 'danger'));

CREATE TABLE alert_channels (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('email', 'discord', 'slack', 'ntfy', 'webhook')),
    -- What the page shows: an address, "#homelab", a host. Never a secret.
    name TEXT NOT NULL CHECK (LENGTH(name) BETWEEN 1 AND 100),
    -- The channel's settings (webhook URL, signing secret, ...) as JSON, sealed with APP_KEY.
    config BLOB NOT NULL,
    last_sent_at INTEGER,
    last_failed_at INTEGER,
    last_error TEXT,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER
) STRICT;

CREATE INDEX alert_channels_pool ON alert_channels (pool_id);

-- A pool's settings for one kind of alert. No row: the kind's defaults.
CREATE TABLE alert_rules (
    id INTEGER PRIMARY KEY,
    pool_id INTEGER NOT NULL REFERENCES pools (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('machine_offline', 'machine_online', 'hub_unreachable', 'cpu_high',
        'memory_high', 'disk_high', 'link_down', 'join_failed', 'firewall_failed', 'agent_outdated',
        'machine_joined')),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    -- For cpu_high, memory_high and disk_high.
    threshold_pct REAL CHECK (threshold_pct > 0 AND threshold_pct <= 100),
    -- How long the condition must hold before the alert opens.
    for_secs INTEGER NOT NULL DEFAULT 0 CHECK (for_secs BETWEEN 0 AND 86400),
    updated_at INTEGER NOT NULL,
    UNIQUE (pool_id, kind)
) STRICT;

CREATE TABLE alert_rule_channels (
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    alert_channel_id INTEGER NOT NULL REFERENCES alert_channels (id) ON DELETE RESTRICT,
    PRIMARY KEY (alert_rule_id, alert_channel_id)
) STRICT;

-- One row per firing; open while closed_at is null.
CREATE TABLE alert_states (
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    opened_at INTEGER NOT NULL,
    closed_at INTEGER,
    PRIMARY KEY (alert_rule_id, machine_id, opened_at)
) STRICT;

-- At most one open alert per rule and machine: opening is claimed, so it fires once.
CREATE UNIQUE INDEX alert_states_open ON alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL;

-- The send queue. Claimed by whoever sends (status 'sending' until claimed_until), retried
-- with backoff, and kept to show what was sent and what failed.
CREATE TABLE alert_deliveries (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    alert_channel_id INTEGER NOT NULL REFERENCES alert_channels (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    -- The activity event it reports, so the feed can say where it was sent.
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
    created_at INTEGER NOT NULL,
    sent_at INTEGER
) STRICT;

CREATE INDEX alert_deliveries_due ON alert_deliveries (status, next_attempt_at);
CREATE INDEX alert_deliveries_event ON alert_deliveries (activity_event_id);
CREATE INDEX alert_deliveries_channel ON alert_deliveries (alert_channel_id, created_at);
