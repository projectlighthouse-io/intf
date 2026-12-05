-- Append-only activity log (Activity page, audit trail) and the in-app notification feed.

CREATE TABLE activity_events (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    team_id BIGINT NOT NULL REFERENCES teams (id) ON DELETE RESTRICT,
    pool_id BIGINT REFERENCES pools (id) ON DELETE RESTRICT,
    machine_id BIGINT REFERENCES machines (id) ON DELETE RESTRICT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('user', 'agent', 'system')),
    actor_user_id BIGINT REFERENCES users (id) ON DELETE RESTRICT,
    -- machine.joined, terminal.opened, ...; `data` holds that action's fields. Text that
    -- must parse as a JSON object (the code reads and writes it as text).
    action TEXT NOT NULL,
    data TEXT NOT NULL DEFAULT '{}' CHECK (JSONB_TYPEOF(data::JSONB) = 'object'),
    ip TEXT,
    created_at BIGINT NOT NULL,
    -- A user actor names the user; an agent actor is the event's machine.
    CHECK ((actor_kind = 'user') = (actor_user_id IS NOT NULL)),
    CHECK (actor_kind <> 'agent' OR machine_id IS NOT NULL)
);

CREATE INDEX activity_events_team ON activity_events (team_id, created_at);
CREATE INDEX activity_events_machine ON activity_events (machine_id, created_at);

CREATE TABLE notifications (
    id BIGSERIAL PRIMARY KEY,
    uuid UUID NOT NULL UNIQUE,
    user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    activity_event_id BIGINT REFERENCES activity_events (id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    body TEXT,
    -- In-app path, e.g. /pools/<uuid>/machines/<uuid>.
    link TEXT,
    read_at BIGINT,
    created_at BIGINT NOT NULL
);

CREATE INDEX notifications_user ON notifications (user_id, read_at);
