-- Join tokens and the attempts made with them.

create table join_tokens (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    pool_id integer not null references pools (id) on delete restrict,
    name text not null check (length(name) between 1 and 100),
    -- First characters, shown so people can tell tokens apart, e.g. join_r8Vn.
    prefix text not null,
    -- SHA-256 of the token. The token itself is shown once and never stored.
    token_hash blob not null unique check (length(token_hash) = 32),
    kind text not null default 'single_use' check (kind in ('single_use', 'reusable')),
    max_uses integer not null default 1 check (max_uses >= 1 and (kind = 'reusable' or max_uses = 1)),
    use_count integer not null default 0 check (use_count between 0 and max_uses),
    -- JSON array of labels given to machines that join with this token.
    default_labels text not null default '[]' check (json_valid(default_labels) and json_type(default_labels) = 'array'),
    expires_at integer not null,
    revoked_at integer,
    created_by integer not null references users (id) on delete restrict,
    created_at integer not null
) strict;

create index join_tokens_pool on join_tokens (pool_id);

create table join_attempts (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    join_token_id integer not null references join_tokens (id) on delete restrict,
    -- Null if rejected before a machine row exists.
    machine_id integer references machines (id) on delete restrict,
    source_ip text,
    -- All five steps, in order: [{"step", "status", "started_at", "finished_at"}, ...].
    steps text not null check (json_valid(steps) and json_type(steps) = 'array'),
    -- {"step", "at", "code", ...}; null when nothing failed.
    last_error text check (last_error is null or json_valid(last_error)),
    created_at integer not null
) strict;

create index join_attempts_token on join_attempts (join_token_id);
create index join_attempts_machine on join_attempts (machine_id);
