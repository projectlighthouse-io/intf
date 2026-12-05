-- intf: network traffic per sample (bytes since the previous one), and rollups so charts
-- can show weeks without keeping every sample: one row per machine per minute (kept 14
-- days) and per hour (kept a year). Raw samples are kept 48 hours.
ALTER TABLE machine_metrics ADD COLUMN net_rx_bytes BIGINT CHECK (net_rx_bytes >= 0);
ALTER TABLE machine_metrics ADD COLUMN net_tx_bytes BIGINT CHECK (net_tx_bytes >= 0);

CREATE TABLE metric_rollups (
    machine_id BIGINT NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    size TEXT NOT NULL CHECK (size IN ('minute', 'hour')),
    -- Start of the minute or hour, unix seconds.
    bucket_at BIGINT NOT NULL,
    cpu_avg DOUBLE PRECISION,
    cpu_max DOUBLE PRECISION,
    mem_used_avg BIGINT,
    disk_used_max BIGINT,
    -- Bytes moved during the bucket.
    net_rx_bytes BIGINT,
    net_tx_bytes BIGINT,
    PRIMARY KEY (machine_id, size, bucket_at)
);

CREATE INDEX metric_rollups_bucket ON metric_rollups (size, bucket_at);
