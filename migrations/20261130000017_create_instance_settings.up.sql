-- Settings for this self-hosted install: one row per key, value is JSON typed in Rust.
CREATE TABLE instance_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (JSON_VALID(value)),
    updated_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
