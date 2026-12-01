-- intf: network traffic per sample (bytes since the previous one), and rollups so charts
-- can show weeks without keeping every sample: one row per machine per minute (kept 14
-- days) and per hour (kept a year). Raw samples are kept 48 hours.
ALTER TABLE machine_metrics ADD COLUMN net_rx_bytes INTEGER CHECK (net_rx_bytes >= 0);
ALTER TABLE machine_metrics ADD COLUMN net_tx_bytes INTEGER CHECK (net_tx_bytes >= 0);

CREATE TABLE metric_rollups (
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

CREATE INDEX metric_rollups_bucket ON metric_rollups (size, bucket_at);
