-- intf's schema on Postgres, as the legacy sqlx migrations (database/legacy/postgres) left
-- it at 20261204000200 (pg_dump --schema-only, without session settings, ownership and the
-- `public.` prefix). Run once, by
-- database/migrations/0001_01_01_000000_create_intf_schema.rs, on a new database. Squashed,
-- not edited: change the schema with a new migration instead.

CREATE EXTENSION IF NOT EXISTS citext;

CREATE TABLE access_rules (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    pool_id bigint NOT NULL,
    name text NOT NULL,
    from_kind text NOT NULL,
    from_machine_id bigint,
    from_label text,
    to_kind text NOT NULL,
    to_machine_id bigint,
    to_label text,
    protocol text NOT NULL,
    ports jsonb DEFAULT '[]'::jsonb NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    created_by bigint NOT NULL,
    created_at timestamp(6) without time zone NOT NULL,
    updated_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT access_rules_check CHECK (((from_kind = 'machine'::text) = (from_machine_id IS NOT NULL))),
    CONSTRAINT access_rules_check1 CHECK (((from_kind = 'label'::text) = (from_label IS NOT NULL))),
    CONSTRAINT access_rules_check2 CHECK (((to_kind = 'machine'::text) = (to_machine_id IS NOT NULL))),
    CONSTRAINT access_rules_check3 CHECK (((to_kind = 'label'::text) = (to_label IS NOT NULL))),
    CONSTRAINT access_rules_from_kind_check CHECK ((from_kind = ANY (ARRAY['any_machine'::text, 'machine'::text, 'label'::text]))),
    CONSTRAINT access_rules_from_label_check CHECK (((length(from_label) >= 1) AND (length(from_label) <= 63))),
    CONSTRAINT access_rules_name_check CHECK (((length(name) >= 1) AND (length(name) <= 63))),
    CONSTRAINT access_rules_ports_check CHECK ((jsonb_typeof(ports) = 'array'::text)),
    CONSTRAINT access_rules_protocol_check CHECK ((protocol = ANY (ARRAY['tcp'::text, 'udp'::text, 'icmp'::text, 'any'::text]))),
    CONSTRAINT access_rules_to_kind_check CHECK ((to_kind = ANY (ARRAY['any_machine'::text, 'machine'::text, 'label'::text]))),
    CONSTRAINT access_rules_to_label_check CHECK (((length(to_label) >= 1) AND (length(to_label) <= 63)))
);

CREATE SEQUENCE access_rules_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE access_rules_id_seq OWNED BY access_rules.id;

CREATE TABLE activity_events (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    team_id bigint NOT NULL,
    pool_id bigint,
    machine_id bigint,
    actor_kind text NOT NULL,
    actor_user_id bigint,
    action text NOT NULL,
    data text DEFAULT '{}'::text NOT NULL,
    ip text,
    created_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT activity_events_actor_kind_check CHECK ((actor_kind = ANY (ARRAY['user'::text, 'agent'::text, 'system'::text]))),
    CONSTRAINT activity_events_check CHECK (((actor_kind = 'user'::text) = (actor_user_id IS NOT NULL))),
    CONSTRAINT activity_events_check1 CHECK (((actor_kind <> 'agent'::text) OR (machine_id IS NOT NULL))),
    CONSTRAINT activity_events_data_check CHECK ((jsonb_typeof((data)::jsonb) = 'object'::text))
);

CREATE SEQUENCE activity_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE activity_events_id_seq OWNED BY activity_events.id;

CREATE TABLE agent_connections (
    id bigint NOT NULL,
    machine_id bigint NOT NULL,
    agent_version text,
    remote_addr text,
    connected_at bigint NOT NULL,
    disconnected_at bigint,
    disconnect_reason text,
    CONSTRAINT agent_connections_disconnect_reason_check CHECK ((disconnect_reason = ANY (ARRAY['agent_stopped'::text, 'network_lost'::text, 'server_restart'::text, 'replaced'::text, 'removed'::text])))
);

CREATE SEQUENCE agent_connections_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE agent_connections_id_seq OWNED BY agent_connections.id;

CREATE TABLE agent_rollouts (
    version text NOT NULL,
    machine_id bigint NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    "position" bigint NOT NULL,
    started_at bigint,
    finished_at bigint,
    error text,
    created_by bigint NOT NULL,
    created_at timestamp(6) without time zone NOT NULL,
    id bigint NOT NULL,
    CONSTRAINT agent_rollouts_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'updating'::text, 'done'::text, 'rolled_back'::text, 'failed'::text]))),
    CONSTRAINT agent_rollouts_version_check CHECK (((length(version) >= 1) AND (length(version) <= 64)))
);

CREATE SEQUENCE agent_rollouts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE agent_rollouts_id_seq OWNED BY agent_rollouts.id;

CREATE TABLE alert_channels (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    pool_id bigint NOT NULL,
    kind text NOT NULL,
    name text NOT NULL,
    config bytea NOT NULL,
    last_sent_at bigint,
    last_failed_at bigint,
    last_error text,
    created_by bigint NOT NULL,
    created_at timestamp(6) without time zone NOT NULL,
    deleted_at bigint,
    CONSTRAINT alert_channels_kind_check CHECK ((kind = ANY (ARRAY['email'::text, 'discord'::text, 'slack'::text, 'ntfy'::text, 'webhook'::text]))),
    CONSTRAINT alert_channels_name_check CHECK (((length(name) >= 1) AND (length(name) <= 100)))
);

CREATE SEQUENCE alert_channels_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE alert_channels_id_seq OWNED BY alert_channels.id;

CREATE TABLE alert_deliveries (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    alert_channel_id bigint NOT NULL,
    machine_id bigint,
    activity_event_id bigint,
    event text NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    link text,
    status text DEFAULT 'pending'::text NOT NULL,
    attempts bigint DEFAULT 0 NOT NULL,
    next_attempt_at bigint NOT NULL,
    claimed_until bigint,
    last_error text,
    created_at timestamp(6) without time zone NOT NULL,
    sent_at bigint,
    CONSTRAINT alert_deliveries_attempts_check CHECK ((attempts >= 0)),
    CONSTRAINT alert_deliveries_event_check CHECK ((event = ANY (ARRAY['opened'::text, 'closed'::text, 'test'::text]))),
    CONSTRAINT alert_deliveries_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'sending'::text, 'sent'::text, 'failed'::text])))
);

CREATE SEQUENCE alert_deliveries_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE alert_deliveries_id_seq OWNED BY alert_deliveries.id;

CREATE TABLE alert_rule_channels (
    alert_rule_id bigint NOT NULL,
    alert_channel_id bigint NOT NULL
);

CREATE TABLE alert_rules (
    id bigint NOT NULL,
    pool_id bigint NOT NULL,
    kind text NOT NULL,
    enabled boolean NOT NULL,
    threshold_pct double precision,
    for_secs bigint DEFAULT 0 NOT NULL,
    updated_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT alert_rules_for_secs_check CHECK (((for_secs >= 0) AND (for_secs <= 86400))),
    CONSTRAINT alert_rules_kind_check CHECK ((kind = ANY (ARRAY['machine_offline'::text, 'machine_online'::text, 'hub_unreachable'::text, 'cpu_high'::text, 'memory_high'::text, 'disk_high'::text, 'link_down'::text, 'join_failed'::text, 'firewall_failed'::text, 'agent_outdated'::text, 'machine_joined'::text]))),
    CONSTRAINT alert_rules_threshold_pct_check CHECK (((threshold_pct > (0)::double precision) AND (threshold_pct <= (100)::double precision)))
);

CREATE SEQUENCE alert_rules_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE alert_rules_id_seq OWNED BY alert_rules.id;

CREATE TABLE alert_states (
    alert_rule_id bigint NOT NULL,
    machine_id bigint NOT NULL,
    opened_at bigint NOT NULL,
    closed_at bigint,
    id bigint NOT NULL
);

CREATE SEQUENCE alert_states_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE alert_states_id_seq OWNED BY alert_states.id;

CREATE TABLE api_tokens (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    user_id bigint NOT NULL,
    name text NOT NULL,
    token_hash text NOT NULL,
    expires_at bigint,
    created_at timestamp(6) without time zone DEFAULT (now() AT TIME ZONE 'UTC'::text) NOT NULL,
    scopes jsonb DEFAULT '[]'::jsonb NOT NULL,
    last_used_at bigint
);

CREATE SEQUENCE api_tokens_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE api_tokens_id_seq OWNED BY api_tokens.id;

CREATE TABLE backup_codes (
    id bigint NOT NULL,
    user_id bigint NOT NULL,
    code_hash bytea NOT NULL,
    used_at bigint
);

CREATE SEQUENCE backup_codes_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE backup_codes_id_seq OWNED BY backup_codes.id;

CREATE TABLE email_verifications (
    id bigint NOT NULL,
    user_id bigint NOT NULL,
    email citext NOT NULL,
    token_hash bytea NOT NULL,
    expires_at bigint NOT NULL,
    verified_at bigint,
    created_at timestamp(6) without time zone NOT NULL
);

CREATE SEQUENCE email_verifications_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE email_verifications_id_seq OWNED BY email_verifications.id;

CREATE TABLE firewall_states (
    machine_id bigint NOT NULL,
    rules_version bigint NOT NULL,
    applied_at bigint,
    error text,
    dropped_packets bigint DEFAULT 0 NOT NULL,
    updated_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT firewall_states_dropped_packets_check CHECK ((dropped_packets >= 0))
);

CREATE TABLE instance_settings (
    key text NOT NULL,
    value jsonb NOT NULL,
    updated_at timestamp(6) without time zone NOT NULL
);

CREATE TABLE join_attempts (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    join_token_id bigint NOT NULL,
    machine_id bigint,
    source_ip text,
    steps jsonb NOT NULL,
    last_error jsonb,
    created_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT join_attempts_steps_check CHECK ((jsonb_typeof(steps) = 'array'::text))
);

CREATE SEQUENCE join_attempts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE join_attempts_id_seq OWNED BY join_attempts.id;

CREATE TABLE join_tokens (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    pool_id bigint NOT NULL,
    name text NOT NULL,
    prefix text NOT NULL,
    token_hash bytea NOT NULL,
    kind text DEFAULT 'single_use'::text NOT NULL,
    max_uses bigint DEFAULT 1 NOT NULL,
    use_count bigint DEFAULT 0 NOT NULL,
    default_labels jsonb DEFAULT '[]'::jsonb NOT NULL,
    expires_at bigint NOT NULL,
    revoked_at bigint,
    created_by bigint NOT NULL,
    created_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT join_tokens_check CHECK (((max_uses >= 1) AND ((kind = 'reusable'::text) OR (max_uses = 1)))),
    CONSTRAINT join_tokens_check1 CHECK (((use_count >= 0) AND (use_count <= max_uses))),
    CONSTRAINT join_tokens_default_labels_check CHECK ((jsonb_typeof(default_labels) = 'array'::text)),
    CONSTRAINT join_tokens_kind_check CHECK ((kind = ANY (ARRAY['single_use'::text, 'reusable'::text]))),
    CONSTRAINT join_tokens_name_check CHECK (((length(name) >= 1) AND (length(name) <= 100))),
    CONSTRAINT join_tokens_token_hash_check CHECK ((length(token_hash) = 32))
);

CREATE SEQUENCE join_tokens_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE join_tokens_id_seq OWNED BY join_tokens.id;

CREATE TABLE known_devices (
    user_id bigint NOT NULL,
    device text NOT NULL,
    first_seen_at bigint NOT NULL,
    id bigint NOT NULL,
    CONSTRAINT known_devices_device_check CHECK (((length(device) >= 1) AND (length(device) <= 100)))
);

CREATE SEQUENCE known_devices_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE known_devices_id_seq OWNED BY known_devices.id;

CREATE TABLE log_lines (
    id bigint NOT NULL,
    log_source_id bigint NOT NULL,
    logged_at bigint NOT NULL,
    level text NOT NULL,
    message text NOT NULL,
    message_tsv tsvector GENERATED ALWAYS AS (to_tsvector('simple'::regconfig, message)) STORED,
    CONSTRAINT log_lines_level_check CHECK ((level = ANY (ARRAY['debug'::text, 'info'::text, 'notice'::text, 'warning'::text, 'error'::text, 'critical'::text])))
);

CREATE SEQUENCE log_lines_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE log_lines_id_seq OWNED BY log_lines.id;

CREATE TABLE log_sources (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    machine_id bigint NOT NULL,
    kind text NOT NULL,
    target text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    dropped_lines bigint DEFAULT 0 NOT NULL,
    error text,
    created_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT log_sources_dropped_lines_check CHECK ((dropped_lines >= 0)),
    CONSTRAINT log_sources_kind_check CHECK ((kind = ANY (ARRAY['journald_unit'::text, 'file'::text]))),
    CONSTRAINT log_sources_target_check CHECK (((length(target) >= 1) AND (length(target) <= 255)))
);

CREATE SEQUENCE log_sources_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE log_sources_id_seq OWNED BY log_sources.id;

CREATE TABLE machine_facts (
    machine_id bigint NOT NULL,
    arch text,
    os text,
    kernel text,
    agent_version text,
    cpu_cores integer,
    memory_bytes bigint,
    disk_bytes bigint,
    reported_at bigint NOT NULL,
    terminal_users jsonb DEFAULT '[]'::jsonb NOT NULL,
    booted_at bigint,
    CONSTRAINT machine_facts_arch_check CHECK ((arch = ANY (ARRAY['x86_64'::text, 'aarch64'::text, 'armv7'::text]))),
    CONSTRAINT machine_facts_cpu_cores_check CHECK ((cpu_cores > 0)),
    CONSTRAINT machine_facts_disk_bytes_check CHECK ((disk_bytes >= 0)),
    CONSTRAINT machine_facts_memory_bytes_check CHECK ((memory_bytes >= 0)),
    CONSTRAINT machine_facts_terminal_users_check CHECK ((jsonb_typeof(terminal_users) = 'array'::text))
);

CREATE TABLE machine_labels (
    machine_id bigint NOT NULL,
    label text NOT NULL,
    id bigint NOT NULL,
    CONSTRAINT machine_labels_label_check CHECK (((length(label) >= 1) AND (length(label) <= 63)))
);

CREATE SEQUENCE machine_labels_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE machine_labels_id_seq OWNED BY machine_labels.id;

CREATE TABLE machine_metrics (
    machine_id bigint NOT NULL,
    recorded_at bigint NOT NULL,
    cpu_pct double precision,
    load_1m double precision,
    mem_used_bytes bigint,
    disk_used_bytes bigint,
    temp_c double precision,
    swap_used_bytes bigint,
    net_rx_bytes bigint,
    net_tx_bytes bigint,
    id bigint NOT NULL,
    CONSTRAINT machine_metrics_cpu_pct_check CHECK (((cpu_pct >= (0)::double precision) AND (cpu_pct <= (100)::double precision))),
    CONSTRAINT machine_metrics_disk_used_bytes_check CHECK ((disk_used_bytes >= 0)),
    CONSTRAINT machine_metrics_load_1m_check CHECK ((load_1m >= (0)::double precision)),
    CONSTRAINT machine_metrics_mem_used_bytes_check CHECK ((mem_used_bytes >= 0)),
    CONSTRAINT machine_metrics_net_rx_bytes_check CHECK ((net_rx_bytes >= 0)),
    CONSTRAINT machine_metrics_net_tx_bytes_check CHECK ((net_tx_bytes >= 0))
);

CREATE SEQUENCE machine_metrics_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE machine_metrics_id_seq OWNED BY machine_metrics.id;

CREATE TABLE machine_presence (
    machine_id bigint NOT NULL,
    wg_endpoint text,
    public_ip text,
    behind_nat boolean DEFAULT true NOT NULL,
    last_handshake_at bigint,
    last_seen_at bigint,
    updated_at timestamp(6) without time zone NOT NULL,
    offline_since bigint
);

CREATE TABLE machines (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    pool_id bigint NOT NULL,
    name text NOT NULL,
    kind text NOT NULL,
    status text DEFAULT 'joining'::text NOT NULL,
    note text,
    location text,
    mesh_ip text NOT NULL,
    wg_public_key text NOT NULL,
    joined_at bigint,
    removed_at bigint,
    created_by bigint,
    created_at timestamp(6) without time zone NOT NULL,
    agent_secret_hash bytea,
    maintenance_since bigint,
    maintenance_until bigint,
    maintenance_note text,
    isolated boolean DEFAULT false NOT NULL,
    CONSTRAINT machines_agent_secret_hash_check CHECK (((agent_secret_hash IS NULL) OR (length(agent_secret_hash) = 32))),
    CONSTRAINT machines_kind_check CHECK ((kind = ANY (ARRAY['linux'::text, 'mac'::text, 'raspberry_pi'::text]))),
    CONSTRAINT machines_maintenance_note_check CHECK ((length(maintenance_note) <= 200)),
    CONSTRAINT machines_name_check CHECK (((length(name) >= 1) AND (length(name) <= 63))),
    CONSTRAINT machines_status_check CHECK ((status = ANY (ARRAY['joining'::text, 'online'::text, 'offline'::text, 'join_failed'::text, 'removed'::text])))
);

CREATE SEQUENCE machines_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE machines_id_seq OWNED BY machines.id;

CREATE TABLE mesh_links (
    id bigint NOT NULL,
    pool_id bigint NOT NULL,
    machine_a_id bigint NOT NULL,
    machine_b_id bigint NOT NULL,
    path text NOT NULL,
    last_handshake_at bigint,
    latency_ms double precision,
    rx_bytes bigint DEFAULT 0 NOT NULL,
    tx_bytes bigint DEFAULT 0 NOT NULL,
    updated_at timestamp(6) without time zone NOT NULL,
    CONSTRAINT mesh_links_check CHECK ((machine_a_id < machine_b_id)),
    CONSTRAINT mesh_links_latency_ms_check CHECK ((latency_ms >= (0)::double precision)),
    CONSTRAINT mesh_links_path_check CHECK ((path = ANY (ARRAY['via_hub'::text, 'direct'::text, 'relayed'::text]))),
    CONSTRAINT mesh_links_rx_bytes_check CHECK ((rx_bytes >= 0)),
    CONSTRAINT mesh_links_tx_bytes_check CHECK ((tx_bytes >= 0))
);

CREATE SEQUENCE mesh_links_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE mesh_links_id_seq OWNED BY mesh_links.id;

CREATE TABLE metric_rollups (
    machine_id bigint NOT NULL,
    size text NOT NULL,
    bucket_at bigint NOT NULL,
    cpu_avg double precision,
    cpu_max double precision,
    mem_used_avg bigint,
    disk_used_max bigint,
    net_rx_bytes bigint,
    net_tx_bytes bigint,
    id bigint NOT NULL,
    CONSTRAINT metric_rollups_size_check CHECK ((size = ANY (ARRAY['minute'::text, 'hour'::text])))
);

CREATE SEQUENCE metric_rollups_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE metric_rollups_id_seq OWNED BY metric_rollups.id;

CREATE TABLE notifications (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    user_id bigint NOT NULL,
    activity_event_id bigint,
    title text NOT NULL,
    body text,
    link text,
    read_at bigint,
    created_at timestamp(6) without time zone NOT NULL,
    tone text DEFAULT 'ink'::text NOT NULL,
    CONSTRAINT notifications_tone_check CHECK ((tone = ANY (ARRAY['ink'::text, 'ok'::text, 'warn'::text, 'danger'::text])))
);

CREATE SEQUENCE notifications_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE notifications_id_seq OWNED BY notifications.id;

CREATE TABLE organization_members (
    organization_id bigint NOT NULL,
    user_id bigint NOT NULL,
    role text NOT NULL
);

CREATE TABLE organizations (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    name text NOT NULL
);

CREATE SEQUENCE organizations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE organizations_id_seq OWNED BY organizations.id;

CREATE TABLE passkeys (
    id bigint NOT NULL,
    public_id uuid NOT NULL,
    user_id bigint NOT NULL,
    name text NOT NULL,
    credential_id bytea NOT NULL,
    user_handle uuid NOT NULL,
    credential jsonb NOT NULL,
    last_used_at bigint,
    created_at timestamp(6) without time zone NOT NULL
);

CREATE SEQUENCE passkeys_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE passkeys_id_seq OWNED BY passkeys.id;

CREATE TABLE password_resets (
    user_id bigint NOT NULL,
    token_hash text NOT NULL,
    created_at timestamp(6) without time zone NOT NULL
);

CREATE TABLE ping_runs (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    from_machine_id bigint,
    to_machine_id bigint NOT NULL,
    requested_by bigint NOT NULL,
    sent bigint NOT NULL,
    received bigint NOT NULL,
    avg_ms double precision,
    created_at timestamp(6) without time zone NOT NULL,
    replies jsonb,
    CONSTRAINT ping_runs_avg_ms_check CHECK ((avg_ms >= (0)::double precision)),
    CONSTRAINT ping_runs_check CHECK (((received >= 0) AND (received <= sent))),
    CONSTRAINT ping_runs_sent_check CHECK ((sent >= 0))
);

CREATE SEQUENCE ping_runs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE ping_runs_id_seq OWNED BY ping_runs.id;

CREATE TABLE pools (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    team_id bigint NOT NULL,
    name text NOT NULL,
    slug text NOT NULL,
    description text,
    mesh_cidr text NOT NULL,
    wg_port integer DEFAULT 51820 NOT NULL,
    keepalive_secs bigint DEFAULT 25 NOT NULL,
    hub_machine_id bigint,
    keys_rotated_at bigint,
    created_at timestamp(6) without time zone NOT NULL,
    deleted_at bigint,
    access_mode text DEFAULT 'allow_all'::text NOT NULL,
    log_retention_days integer DEFAULT 7 NOT NULL,
    CONSTRAINT pools_access_mode_check CHECK ((access_mode = ANY (ARRAY['allow_all'::text, 'default_deny'::text]))),
    CONSTRAINT pools_keepalive_secs_check CHECK (((keepalive_secs >= 1) AND (keepalive_secs <= 3600))),
    CONSTRAINT pools_log_retention_days_check CHECK (((log_retention_days >= 1) AND (log_retention_days <= 365))),
    CONSTRAINT pools_name_check CHECK (((length(name) >= 1) AND (length(name) <= 63))),
    CONSTRAINT pools_slug_check CHECK (((length(slug) >= 1) AND (length(slug) <= 63))),
    CONSTRAINT pools_wg_port_check CHECK (((wg_port >= 1) AND (wg_port <= 65535)))
);

CREATE SEQUENCE pools_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE pools_id_seq OWNED BY pools.id;

CREATE TABLE sessions (
    id character varying(255) CONSTRAINT sessions_id_not_null1 NOT NULL,
    user_id bigint,
    ip_address character varying(45),
    user_agent text,
    payload text NOT NULL,
    last_activity timestamp(6) without time zone NOT NULL
);

CREATE TABLE social_accounts (
    id bigint NOT NULL,
    user_id bigint NOT NULL,
    provider text NOT NULL,
    provider_id text NOT NULL,
    created_at timestamp(6) without time zone DEFAULT (now() AT TIME ZONE 'UTC'::text) NOT NULL,
    email text,
    username text,
    avatar_url text,
    last_used_at bigint
);

CREATE SEQUENCE social_accounts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE social_accounts_id_seq OWNED BY social_accounts.id;

CREATE TABLE team_invitations (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    scope text NOT NULL,
    scope_id bigint NOT NULL,
    email text NOT NULL,
    role text NOT NULL,
    token_hash text NOT NULL,
    invited_by bigint NOT NULL,
    expires_at bigint NOT NULL
);

CREATE SEQUENCE team_invitations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE team_invitations_id_seq OWNED BY team_invitations.id;

CREATE TABLE team_members (
    team_id bigint NOT NULL,
    user_id bigint NOT NULL,
    role text NOT NULL
);

CREATE TABLE teams (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    organization_id bigint,
    name text NOT NULL,
    mesh_range text DEFAULT '10.80.0.0/16'::text NOT NULL
);

CREATE SEQUENCE teams_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE teams_id_seq OWNED BY teams.id;

CREATE TABLE terminal_sessions (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    machine_id bigint NOT NULL,
    user_id bigint NOT NULL,
    unix_user text NOT NULL,
    started_at bigint NOT NULL,
    ended_at bigint,
    end_reason text,
    CONSTRAINT terminal_sessions_end_reason_check CHECK ((end_reason = ANY (ARRAY['closed'::text, 'idle_timeout'::text, 'disconnected'::text, 'machine_offline'::text]))),
    CONSTRAINT terminal_sessions_unix_user_check CHECK (((length(unix_user) >= 1) AND (length(unix_user) <= 32)))
);

CREATE SEQUENCE terminal_sessions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE terminal_sessions_id_seq OWNED BY terminal_sessions.id;

CREATE TABLE totp_secrets (
    user_id bigint NOT NULL,
    secret_encrypted bytea NOT NULL,
    confirmed_at bigint,
    last_used_step bigint,
    created_at timestamp(6) without time zone NOT NULL
);

CREATE TABLE trusted_devices (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    user_id bigint NOT NULL,
    token_hash bytea NOT NULL,
    user_agent text,
    ip text,
    expires_at bigint NOT NULL,
    last_used_at bigint,
    created_at timestamp(6) without time zone NOT NULL
);

CREATE SEQUENCE trusted_devices_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE trusted_devices_id_seq OWNED BY trusted_devices.id;

CREATE TABLE users (
    id bigint NOT NULL,
    uuid uuid NOT NULL,
    name text,
    email citext NOT NULL,
    password_hash text,
    remember_token text,
    created_at timestamp(6) without time zone DEFAULT (now() AT TIME ZONE 'UTC'::text) NOT NULL,
    email_verified_at bigint,
    current_team_id bigint,
    password_changed_at bigint
);

CREATE SEQUENCE users_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE users_id_seq OWNED BY users.id;

ALTER TABLE ONLY access_rules ALTER COLUMN id SET DEFAULT nextval('access_rules_id_seq'::regclass);

ALTER TABLE ONLY activity_events ALTER COLUMN id SET DEFAULT nextval('activity_events_id_seq'::regclass);

ALTER TABLE ONLY agent_connections ALTER COLUMN id SET DEFAULT nextval('agent_connections_id_seq'::regclass);

ALTER TABLE ONLY agent_rollouts ALTER COLUMN id SET DEFAULT nextval('agent_rollouts_id_seq'::regclass);

ALTER TABLE ONLY alert_channels ALTER COLUMN id SET DEFAULT nextval('alert_channels_id_seq'::regclass);

ALTER TABLE ONLY alert_deliveries ALTER COLUMN id SET DEFAULT nextval('alert_deliveries_id_seq'::regclass);

ALTER TABLE ONLY alert_rules ALTER COLUMN id SET DEFAULT nextval('alert_rules_id_seq'::regclass);

ALTER TABLE ONLY alert_states ALTER COLUMN id SET DEFAULT nextval('alert_states_id_seq'::regclass);

ALTER TABLE ONLY api_tokens ALTER COLUMN id SET DEFAULT nextval('api_tokens_id_seq'::regclass);

ALTER TABLE ONLY backup_codes ALTER COLUMN id SET DEFAULT nextval('backup_codes_id_seq'::regclass);

ALTER TABLE ONLY email_verifications ALTER COLUMN id SET DEFAULT nextval('email_verifications_id_seq'::regclass);

ALTER TABLE ONLY join_attempts ALTER COLUMN id SET DEFAULT nextval('join_attempts_id_seq'::regclass);

ALTER TABLE ONLY join_tokens ALTER COLUMN id SET DEFAULT nextval('join_tokens_id_seq'::regclass);

ALTER TABLE ONLY known_devices ALTER COLUMN id SET DEFAULT nextval('known_devices_id_seq'::regclass);

ALTER TABLE ONLY log_lines ALTER COLUMN id SET DEFAULT nextval('log_lines_id_seq'::regclass);

ALTER TABLE ONLY log_sources ALTER COLUMN id SET DEFAULT nextval('log_sources_id_seq'::regclass);

ALTER TABLE ONLY machine_labels ALTER COLUMN id SET DEFAULT nextval('machine_labels_id_seq'::regclass);

ALTER TABLE ONLY machine_metrics ALTER COLUMN id SET DEFAULT nextval('machine_metrics_id_seq'::regclass);

ALTER TABLE ONLY machines ALTER COLUMN id SET DEFAULT nextval('machines_id_seq'::regclass);

ALTER TABLE ONLY mesh_links ALTER COLUMN id SET DEFAULT nextval('mesh_links_id_seq'::regclass);

ALTER TABLE ONLY metric_rollups ALTER COLUMN id SET DEFAULT nextval('metric_rollups_id_seq'::regclass);

ALTER TABLE ONLY notifications ALTER COLUMN id SET DEFAULT nextval('notifications_id_seq'::regclass);

ALTER TABLE ONLY organizations ALTER COLUMN id SET DEFAULT nextval('organizations_id_seq'::regclass);

ALTER TABLE ONLY passkeys ALTER COLUMN id SET DEFAULT nextval('passkeys_id_seq'::regclass);

ALTER TABLE ONLY ping_runs ALTER COLUMN id SET DEFAULT nextval('ping_runs_id_seq'::regclass);

ALTER TABLE ONLY pools ALTER COLUMN id SET DEFAULT nextval('pools_id_seq'::regclass);

ALTER TABLE ONLY social_accounts ALTER COLUMN id SET DEFAULT nextval('social_accounts_id_seq'::regclass);

ALTER TABLE ONLY team_invitations ALTER COLUMN id SET DEFAULT nextval('team_invitations_id_seq'::regclass);

ALTER TABLE ONLY teams ALTER COLUMN id SET DEFAULT nextval('teams_id_seq'::regclass);

ALTER TABLE ONLY terminal_sessions ALTER COLUMN id SET DEFAULT nextval('terminal_sessions_id_seq'::regclass);

ALTER TABLE ONLY trusted_devices ALTER COLUMN id SET DEFAULT nextval('trusted_devices_id_seq'::regclass);

ALTER TABLE ONLY users ALTER COLUMN id SET DEFAULT nextval('users_id_seq'::regclass);

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_pkey PRIMARY KEY (id);

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_pkey PRIMARY KEY (id);

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY agent_connections
    ADD CONSTRAINT agent_connections_pkey PRIMARY KEY (id);

ALTER TABLE ONLY agent_rollouts
    ADD CONSTRAINT agent_rollouts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY agent_rollouts
    ADD CONSTRAINT agent_rollouts_version_machine_id_key UNIQUE (version, machine_id);

ALTER TABLE ONLY alert_channels
    ADD CONSTRAINT alert_channels_pkey PRIMARY KEY (id);

ALTER TABLE ONLY alert_channels
    ADD CONSTRAINT alert_channels_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY alert_deliveries
    ADD CONSTRAINT alert_deliveries_pkey PRIMARY KEY (id);

ALTER TABLE ONLY alert_deliveries
    ADD CONSTRAINT alert_deliveries_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY alert_rule_channels
    ADD CONSTRAINT alert_rule_channels_pkey PRIMARY KEY (alert_rule_id, alert_channel_id);

ALTER TABLE ONLY alert_rules
    ADD CONSTRAINT alert_rules_pkey PRIMARY KEY (id);

ALTER TABLE ONLY alert_rules
    ADD CONSTRAINT alert_rules_pool_id_kind_key UNIQUE (pool_id, kind);

ALTER TABLE ONLY alert_states
    ADD CONSTRAINT alert_states_alert_rule_id_machine_id_opened_at_key UNIQUE (alert_rule_id, machine_id, opened_at);

ALTER TABLE ONLY alert_states
    ADD CONSTRAINT alert_states_pkey PRIMARY KEY (id);

ALTER TABLE ONLY api_tokens
    ADD CONSTRAINT api_tokens_pkey PRIMARY KEY (id);

ALTER TABLE ONLY api_tokens
    ADD CONSTRAINT api_tokens_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY api_tokens
    ADD CONSTRAINT api_tokens_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY backup_codes
    ADD CONSTRAINT backup_codes_pkey PRIMARY KEY (id);

ALTER TABLE ONLY email_verifications
    ADD CONSTRAINT email_verifications_pkey PRIMARY KEY (id);

ALTER TABLE ONLY email_verifications
    ADD CONSTRAINT email_verifications_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY firewall_states
    ADD CONSTRAINT firewall_states_pkey PRIMARY KEY (machine_id);

ALTER TABLE ONLY instance_settings
    ADD CONSTRAINT instance_settings_pkey PRIMARY KEY (key);

ALTER TABLE ONLY join_attempts
    ADD CONSTRAINT join_attempts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY join_attempts
    ADD CONSTRAINT join_attempts_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY join_tokens
    ADD CONSTRAINT join_tokens_pkey PRIMARY KEY (id);

ALTER TABLE ONLY join_tokens
    ADD CONSTRAINT join_tokens_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY join_tokens
    ADD CONSTRAINT join_tokens_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY known_devices
    ADD CONSTRAINT known_devices_pkey PRIMARY KEY (id);

ALTER TABLE ONLY known_devices
    ADD CONSTRAINT known_devices_user_id_device_key UNIQUE (user_id, device);

ALTER TABLE ONLY log_lines
    ADD CONSTRAINT log_lines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY log_sources
    ADD CONSTRAINT log_sources_machine_id_kind_target_key UNIQUE (machine_id, kind, target);

ALTER TABLE ONLY log_sources
    ADD CONSTRAINT log_sources_pkey PRIMARY KEY (id);

ALTER TABLE ONLY log_sources
    ADD CONSTRAINT log_sources_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY machine_facts
    ADD CONSTRAINT machine_facts_pkey PRIMARY KEY (machine_id);

ALTER TABLE ONLY machine_labels
    ADD CONSTRAINT machine_labels_machine_id_label_key UNIQUE (machine_id, label);

ALTER TABLE ONLY machine_labels
    ADD CONSTRAINT machine_labels_pkey PRIMARY KEY (id);

ALTER TABLE ONLY machine_metrics
    ADD CONSTRAINT machine_metrics_machine_id_recorded_at_key UNIQUE (machine_id, recorded_at);

ALTER TABLE ONLY machine_metrics
    ADD CONSTRAINT machine_metrics_pkey PRIMARY KEY (id);

ALTER TABLE ONLY machine_presence
    ADD CONSTRAINT machine_presence_pkey PRIMARY KEY (machine_id);

ALTER TABLE ONLY machines
    ADD CONSTRAINT machines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY machines
    ADD CONSTRAINT machines_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY machines
    ADD CONSTRAINT machines_wg_public_key_key UNIQUE (wg_public_key);

ALTER TABLE ONLY mesh_links
    ADD CONSTRAINT mesh_links_machine_a_id_machine_b_id_key UNIQUE (machine_a_id, machine_b_id);

ALTER TABLE ONLY mesh_links
    ADD CONSTRAINT mesh_links_pkey PRIMARY KEY (id);

ALTER TABLE ONLY metric_rollups
    ADD CONSTRAINT metric_rollups_machine_id_size_bucket_at_key UNIQUE (machine_id, size, bucket_at);

ALTER TABLE ONLY metric_rollups
    ADD CONSTRAINT metric_rollups_pkey PRIMARY KEY (id);

ALTER TABLE ONLY notifications
    ADD CONSTRAINT notifications_pkey PRIMARY KEY (id);

ALTER TABLE ONLY notifications
    ADD CONSTRAINT notifications_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY organization_members
    ADD CONSTRAINT organization_members_pkey PRIMARY KEY (organization_id, user_id);

ALTER TABLE ONLY organizations
    ADD CONSTRAINT organizations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY organizations
    ADD CONSTRAINT organizations_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY passkeys
    ADD CONSTRAINT passkeys_credential_id_key UNIQUE (credential_id);

ALTER TABLE ONLY passkeys
    ADD CONSTRAINT passkeys_pkey PRIMARY KEY (id);

ALTER TABLE ONLY passkeys
    ADD CONSTRAINT passkeys_public_id_key UNIQUE (public_id);

ALTER TABLE ONLY password_resets
    ADD CONSTRAINT password_resets_pkey PRIMARY KEY (user_id);

ALTER TABLE ONLY ping_runs
    ADD CONSTRAINT ping_runs_pkey PRIMARY KEY (id);

ALTER TABLE ONLY ping_runs
    ADD CONSTRAINT ping_runs_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY pools
    ADD CONSTRAINT pools_pkey PRIMARY KEY (id);

ALTER TABLE ONLY pools
    ADD CONSTRAINT pools_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY sessions
    ADD CONSTRAINT sessions_pkey PRIMARY KEY (id);

ALTER TABLE ONLY social_accounts
    ADD CONSTRAINT social_accounts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY social_accounts
    ADD CONSTRAINT social_accounts_provider_provider_id_key UNIQUE (provider, provider_id);

ALTER TABLE ONLY team_invitations
    ADD CONSTRAINT team_invitations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY team_invitations
    ADD CONSTRAINT team_invitations_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY team_invitations
    ADD CONSTRAINT team_invitations_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY team_members
    ADD CONSTRAINT team_members_pkey PRIMARY KEY (team_id, user_id);

ALTER TABLE ONLY teams
    ADD CONSTRAINT teams_organization_id_name_key UNIQUE (organization_id, name);

ALTER TABLE ONLY teams
    ADD CONSTRAINT teams_pkey PRIMARY KEY (id);

ALTER TABLE ONLY teams
    ADD CONSTRAINT teams_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY terminal_sessions
    ADD CONSTRAINT terminal_sessions_pkey PRIMARY KEY (id);

ALTER TABLE ONLY terminal_sessions
    ADD CONSTRAINT terminal_sessions_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY totp_secrets
    ADD CONSTRAINT totp_secrets_pkey PRIMARY KEY (user_id);

ALTER TABLE ONLY trusted_devices
    ADD CONSTRAINT trusted_devices_pkey PRIMARY KEY (id);

ALTER TABLE ONLY trusted_devices
    ADD CONSTRAINT trusted_devices_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY trusted_devices
    ADD CONSTRAINT trusted_devices_uuid_key UNIQUE (uuid);

ALTER TABLE ONLY users
    ADD CONSTRAINT users_email_key UNIQUE (email);

ALTER TABLE ONLY users
    ADD CONSTRAINT users_pkey PRIMARY KEY (id);

ALTER TABLE ONLY users
    ADD CONSTRAINT users_uuid_key UNIQUE (uuid);

CREATE INDEX access_rules_pool ON access_rules USING btree (pool_id);

CREATE INDEX activity_events_machine ON activity_events USING btree (machine_id, created_at);

CREATE INDEX activity_events_team ON activity_events USING btree (team_id, created_at);

CREATE INDEX agent_connections_machine ON agent_connections USING btree (machine_id);

CREATE INDEX agent_rollouts_status ON agent_rollouts USING btree (status);

CREATE INDEX alert_channels_pool ON alert_channels USING btree (pool_id);

CREATE INDEX alert_deliveries_channel ON alert_deliveries USING btree (alert_channel_id, created_at);

CREATE INDEX alert_deliveries_due ON alert_deliveries USING btree (status, next_attempt_at);

CREATE INDEX alert_deliveries_event ON alert_deliveries USING btree (activity_event_id);

CREATE UNIQUE INDEX alert_states_open ON alert_states USING btree (alert_rule_id, machine_id) WHERE (closed_at IS NULL);

CREATE INDEX backup_codes_user ON backup_codes USING btree (user_id);

CREATE INDEX email_verifications_user ON email_verifications USING btree (user_id);

CREATE INDEX join_attempts_machine ON join_attempts USING btree (machine_id);

CREATE INDEX join_attempts_token ON join_attempts USING btree (join_token_id);

CREATE INDEX join_tokens_pool ON join_tokens USING btree (pool_id);

CREATE INDEX log_lines_search ON log_lines USING gin (message_tsv);

CREATE INDEX log_lines_source ON log_lines USING btree (log_source_id, logged_at);

CREATE INDEX machine_labels_label ON machine_labels USING btree (label);

CREATE INDEX machine_metrics_recorded ON machine_metrics USING btree (recorded_at);

CREATE UNIQUE INDEX machines_agent_secret ON machines USING btree (agent_secret_hash) WHERE (agent_secret_hash IS NOT NULL);

CREATE UNIQUE INDEX machines_pool_ip ON machines USING btree (pool_id, mesh_ip) WHERE (removed_at IS NULL);

CREATE UNIQUE INDEX machines_pool_name ON machines USING btree (pool_id, name) WHERE (removed_at IS NULL);

CREATE INDEX machines_status ON machines USING btree (status);

CREATE INDEX mesh_links_pool ON mesh_links USING btree (pool_id);

CREATE INDEX metric_rollups_bucket ON metric_rollups USING btree (size, bucket_at);

CREATE INDEX notifications_user ON notifications USING btree (user_id, read_at);

CREATE INDEX organization_members_user ON organization_members USING btree (user_id);

CREATE INDEX passkeys_user ON passkeys USING btree (user_id);

CREATE INDEX ping_runs_to ON ping_runs USING btree (to_machine_id);

CREATE UNIQUE INDEX pools_team_slug ON pools USING btree (team_id, slug) WHERE (deleted_at IS NULL);

CREATE INDEX sessions_last_activity_index ON sessions USING btree (last_activity);

CREATE INDEX sessions_user_id_index ON sessions USING btree (user_id);

CREATE INDEX social_accounts_user_id ON social_accounts USING btree (user_id);

CREATE INDEX team_invitations_scope ON team_invitations USING btree (scope, scope_id);

CREATE INDEX team_members_user ON team_members USING btree (user_id);

CREATE INDEX terminal_sessions_machine ON terminal_sessions USING btree (machine_id);

CREATE INDEX trusted_devices_user ON trusted_devices USING btree (user_id);

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_from_machine_id_fkey FOREIGN KEY (from_machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY access_rules
    ADD CONSTRAINT access_rules_to_machine_id_fkey FOREIGN KEY (to_machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_actor_user_id_fkey FOREIGN KEY (actor_user_id) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY activity_events
    ADD CONSTRAINT activity_events_team_id_fkey FOREIGN KEY (team_id) REFERENCES teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY agent_connections
    ADD CONSTRAINT agent_connections_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY agent_rollouts
    ADD CONSTRAINT agent_rollouts_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY agent_rollouts
    ADD CONSTRAINT agent_rollouts_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_channels
    ADD CONSTRAINT alert_channels_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_channels
    ADD CONSTRAINT alert_channels_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_deliveries
    ADD CONSTRAINT alert_deliveries_activity_event_id_fkey FOREIGN KEY (activity_event_id) REFERENCES activity_events(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_deliveries
    ADD CONSTRAINT alert_deliveries_alert_channel_id_fkey FOREIGN KEY (alert_channel_id) REFERENCES alert_channels(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_deliveries
    ADD CONSTRAINT alert_deliveries_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_rule_channels
    ADD CONSTRAINT alert_rule_channels_alert_channel_id_fkey FOREIGN KEY (alert_channel_id) REFERENCES alert_channels(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_rule_channels
    ADD CONSTRAINT alert_rule_channels_alert_rule_id_fkey FOREIGN KEY (alert_rule_id) REFERENCES alert_rules(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_rules
    ADD CONSTRAINT alert_rules_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_states
    ADD CONSTRAINT alert_states_alert_rule_id_fkey FOREIGN KEY (alert_rule_id) REFERENCES alert_rules(id) ON DELETE RESTRICT;

ALTER TABLE ONLY alert_states
    ADD CONSTRAINT alert_states_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY api_tokens
    ADD CONSTRAINT api_tokens_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY backup_codes
    ADD CONSTRAINT backup_codes_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY email_verifications
    ADD CONSTRAINT email_verifications_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY firewall_states
    ADD CONSTRAINT firewall_states_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY join_attempts
    ADD CONSTRAINT join_attempts_join_token_id_fkey FOREIGN KEY (join_token_id) REFERENCES join_tokens(id) ON DELETE RESTRICT;

ALTER TABLE ONLY join_attempts
    ADD CONSTRAINT join_attempts_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY join_tokens
    ADD CONSTRAINT join_tokens_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY join_tokens
    ADD CONSTRAINT join_tokens_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY known_devices
    ADD CONSTRAINT known_devices_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY log_lines
    ADD CONSTRAINT log_lines_log_source_id_fkey FOREIGN KEY (log_source_id) REFERENCES log_sources(id) ON DELETE RESTRICT;

ALTER TABLE ONLY log_sources
    ADD CONSTRAINT log_sources_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machine_facts
    ADD CONSTRAINT machine_facts_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machine_labels
    ADD CONSTRAINT machine_labels_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machine_metrics
    ADD CONSTRAINT machine_metrics_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machine_presence
    ADD CONSTRAINT machine_presence_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machines
    ADD CONSTRAINT machines_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY machines
    ADD CONSTRAINT machines_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY mesh_links
    ADD CONSTRAINT mesh_links_machine_a_id_fkey FOREIGN KEY (machine_a_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY mesh_links
    ADD CONSTRAINT mesh_links_machine_b_id_fkey FOREIGN KEY (machine_b_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY mesh_links
    ADD CONSTRAINT mesh_links_pool_id_fkey FOREIGN KEY (pool_id) REFERENCES pools(id) ON DELETE RESTRICT;

ALTER TABLE ONLY metric_rollups
    ADD CONSTRAINT metric_rollups_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY notifications
    ADD CONSTRAINT notifications_activity_event_id_fkey FOREIGN KEY (activity_event_id) REFERENCES activity_events(id) ON DELETE RESTRICT;

ALTER TABLE ONLY notifications
    ADD CONSTRAINT notifications_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY organization_members
    ADD CONSTRAINT organization_members_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES organizations(id);

ALTER TABLE ONLY passkeys
    ADD CONSTRAINT passkeys_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY password_resets
    ADD CONSTRAINT password_resets_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY ping_runs
    ADD CONSTRAINT ping_runs_from_machine_id_fkey FOREIGN KEY (from_machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY ping_runs
    ADD CONSTRAINT ping_runs_requested_by_fkey FOREIGN KEY (requested_by) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY ping_runs
    ADD CONSTRAINT ping_runs_to_machine_id_fkey FOREIGN KEY (to_machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY pools
    ADD CONSTRAINT pools_hub_machine FOREIGN KEY (hub_machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY pools
    ADD CONSTRAINT pools_team_id_fkey FOREIGN KEY (team_id) REFERENCES teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY social_accounts
    ADD CONSTRAINT social_accounts_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY team_members
    ADD CONSTRAINT team_members_team_id_fkey FOREIGN KEY (team_id) REFERENCES teams(id);

ALTER TABLE ONLY teams
    ADD CONSTRAINT teams_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES organizations(id);

ALTER TABLE ONLY terminal_sessions
    ADD CONSTRAINT terminal_sessions_machine_id_fkey FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY terminal_sessions
    ADD CONSTRAINT terminal_sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY totp_secrets
    ADD CONSTRAINT totp_secrets_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);

ALTER TABLE ONLY trusted_devices
    ADD CONSTRAINT trusted_devices_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id);
