-- intf: swap in use per sample, and when the machine last booted (for uptime).
ALTER TABLE machine_metrics ADD COLUMN swap_used_bytes INTEGER;
ALTER TABLE machine_facts ADD COLUMN booted_at INTEGER;
