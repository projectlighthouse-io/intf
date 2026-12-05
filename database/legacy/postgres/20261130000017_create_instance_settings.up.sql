-- Settings for this self-hosted install: one row per key, value typed in Rust.
CREATE TABLE instance_settings (
    key TEXT PRIMARY KEY,
    value JSONB NOT NULL,
    updated_at BIGINT NOT NULL
);
