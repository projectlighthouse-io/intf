-- no-transaction
-- intf: Laravel's convention for a table's key (docs/models-plan.md, "Keys and locks"). A model
-- has one key, and these tables had composite primary keys, so their models named one column of
-- the key as the model's key, and anything Laravel did by key (find, save, delete, update of a
-- loaded row) could reach other rows. Each gets a surrogate `id` primary key; the old key stays
-- as a UNIQUE constraint on the same columns, so every unique rule, upsert conflict target and
-- error message (`UNIQUE constraint failed: <table>.<col>, ...`) is unchanged.
--   known_devices    (user_id, device)
--   machine_labels   (machine_id, label)
--   alert_states     (alert_rule_id, machine_id, opened_at), and the open-alert index
--   agent_rollouts   (version, machine_id)
--   machine_metrics  (machine_id, recorded_at)
--   metric_rollups   (machine_id, size, bucket_at)
-- `alert_rule_channels` is a pivot (rules <-> channels) and stays one: no model, no id.
-- SQLite can't add a primary key, so each table is rebuilt (new table, copy in key order so ids
-- follow it, drop, rename, indexes). WITHOUT ROWID tables become rowid tables (the id is the
-- rowid). Foreign keys must be off while a table is dropped, and that pragma does nothing inside
-- a transaction: hence no-transaction, with our own BEGIN/COMMIT (finding 12).
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE known_devices_new (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    device TEXT NOT NULL CHECK (LENGTH(device) BETWEEN 1 AND 100),
    first_seen_at INTEGER NOT NULL,
    UNIQUE (user_id, device)
) STRICT;
INSERT INTO known_devices_new (user_id, device, first_seen_at)
SELECT user_id, device, first_seen_at FROM known_devices ORDER BY user_id, device;
DROP TABLE known_devices;
ALTER TABLE known_devices_new RENAME TO known_devices;

CREATE TABLE machine_labels_new (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    label TEXT NOT NULL CHECK (LENGTH(label) BETWEEN 1 AND 63),
    UNIQUE (machine_id, label)
) STRICT;
INSERT INTO machine_labels_new (machine_id, label)
SELECT machine_id, label FROM machine_labels ORDER BY machine_id, label;
DROP TABLE machine_labels;
ALTER TABLE machine_labels_new RENAME TO machine_labels;
CREATE INDEX machine_labels_label ON machine_labels (label);

CREATE TABLE alert_states_new (
    id INTEGER PRIMARY KEY,
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    opened_at INTEGER NOT NULL,
    closed_at INTEGER,
    UNIQUE (alert_rule_id, machine_id, opened_at)
) STRICT;
INSERT INTO alert_states_new (alert_rule_id, machine_id, opened_at, closed_at)
SELECT alert_rule_id, machine_id, opened_at, closed_at FROM alert_states ORDER BY alert_rule_id, machine_id, opened_at;
DROP TABLE alert_states;
ALTER TABLE alert_states_new RENAME TO alert_states;
CREATE UNIQUE INDEX alert_states_open ON alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL;

CREATE TABLE agent_rollouts_new (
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
INSERT INTO agent_rollouts_new (version, machine_id, status, position, started_at, finished_at, error, created_by, created_at)
SELECT version, machine_id, status, position, started_at, finished_at, error, created_by, created_at
FROM agent_rollouts ORDER BY version, machine_id;
DROP TABLE agent_rollouts;
ALTER TABLE agent_rollouts_new RENAME TO agent_rollouts;
CREATE INDEX agent_rollouts_status ON agent_rollouts (status);

CREATE TABLE machine_metrics_new (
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
INSERT INTO machine_metrics_new (machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c,
    swap_used_bytes, net_rx_bytes, net_tx_bytes)
SELECT machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c, swap_used_bytes,
    net_rx_bytes, net_tx_bytes
FROM machine_metrics ORDER BY machine_id, recorded_at;
DROP TABLE machine_metrics;
ALTER TABLE machine_metrics_new RENAME TO machine_metrics;
CREATE INDEX machine_metrics_recorded ON machine_metrics (recorded_at);

CREATE TABLE metric_rollups_new (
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
INSERT INTO metric_rollups_new (machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, disk_used_max,
    net_rx_bytes, net_tx_bytes)
SELECT machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, disk_used_max, net_rx_bytes, net_tx_bytes
FROM metric_rollups ORDER BY machine_id, size, bucket_at;
DROP TABLE metric_rollups;
ALTER TABLE metric_rollups_new RENAME TO metric_rollups;
CREATE INDEX metric_rollups_bucket ON metric_rollups (size, bucket_at);

COMMIT;
PRAGMA foreign_keys = ON;
