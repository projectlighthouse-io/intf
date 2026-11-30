-- Settings for this self-hosted install: one row per key, value is JSON typed in Rust.
create table instance_settings (
    key text primary key,
    value text not null check (json_valid(value)),
    updated_at integer not null
) strict, without rowid;
