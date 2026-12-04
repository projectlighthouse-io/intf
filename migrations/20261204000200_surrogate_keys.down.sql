-- no-transaction
-- Back to the composite primary keys (dropping the surrogate ids), rebuilding the same tables.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE known_devices_old (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    device TEXT NOT NULL CHECK (LENGTH(device) BETWEEN 1 AND 100),
    first_seen_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, device)
) STRICT;
INSERT INTO known_devices_old (user_id, device, first_seen_at)
SELECT user_id, device, first_seen_at FROM known_devices;
DROP TABLE known_devices;
ALTER TABLE known_devices_old RENAME TO known_devices;

CREATE TABLE machine_labels_old (
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    label TEXT NOT NULL CHECK (LENGTH(label) BETWEEN 1 AND 63),
    PRIMARY KEY (machine_id, label)
) STRICT, WITHOUT ROWID;
INSERT INTO machine_labels_old (machine_id, label) SELECT machine_id, label FROM machine_labels;
DROP TABLE machine_labels;
ALTER TABLE machine_labels_old RENAME TO machine_labels;
CREATE INDEX machine_labels_label ON machine_labels (label);

CREATE TABLE alert_states_old (
    alert_rule_id INTEGER NOT NULL REFERENCES alert_rules (id) ON DELETE RESTRICT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    opened_at INTEGER NOT NULL,
    closed_at INTEGER,
    PRIMARY KEY (alert_rule_id, machine_id, opened_at)
) STRICT;
INSERT INTO alert_states_old (alert_rule_id, machine_id, opened_at, closed_at)
SELECT alert_rule_id, machine_id, opened_at, closed_at FROM alert_states;
DROP TABLE alert_states;
ALTER TABLE alert_states_old RENAME TO alert_states;
CREATE UNIQUE INDEX alert_states_open ON alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL;

CREATE TABLE agent_rollouts_old (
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
INSERT INTO agent_rollouts_old (version, machine_id, status, position, started_at, finished_at, error, created_by, created_at)
SELECT version, machine_id, status, position, started_at, finished_at, error, created_by, created_at FROM agent_rollouts;
DROP TABLE agent_rollouts;
ALTER TABLE agent_rollouts_old RENAME TO agent_rollouts;
CREATE INDEX agent_rollouts_status ON agent_rollouts (status);

CREATE TABLE machine_metrics_old (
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
    PRIMARY KEY (machine_id, recorded_at)
) STRICT, WITHOUT ROWID;
INSERT INTO machine_metrics_old (machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c,
    swap_used_bytes, net_rx_bytes, net_tx_bytes)
SELECT machine_id, recorded_at, cpu_pct, load_1m, mem_used_bytes, disk_used_bytes, temp_c, swap_used_bytes,
    net_rx_bytes, net_tx_bytes
FROM machine_metrics;
DROP TABLE machine_metrics;
ALTER TABLE machine_metrics_old RENAME TO machine_metrics;
CREATE INDEX machine_metrics_recorded ON machine_metrics (recorded_at);

CREATE TABLE metric_rollups_old (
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
    PRIMARY KEY (machine_id, size, bucket_at)
) STRICT, WITHOUT ROWID;
INSERT INTO metric_rollups_old (machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, disk_used_max,
    net_rx_bytes, net_tx_bytes)
SELECT machine_id, size, bucket_at, cpu_avg, cpu_max, mem_used_avg, disk_used_max, net_rx_bytes, net_tx_bytes
FROM metric_rollups;
DROP TABLE metric_rollups;
ALTER TABLE metric_rollups_old RENAME TO metric_rollups;
CREATE INDEX metric_rollups_bucket ON metric_rollups (size, bucket_at);

COMMIT;
PRAGMA foreign_keys = ON;
