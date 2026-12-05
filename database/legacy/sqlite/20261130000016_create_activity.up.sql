-- Append-only activity log (Activity page, audit trail) and the in-app notification feed.

CREATE TABLE activity_events (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    team_id INTEGER NOT NULL REFERENCES teams (id) ON DELETE RESTRICT,
    pool_id INTEGER REFERENCES pools (id) ON DELETE RESTRICT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('user', 'agent', 'system')),
    actor_user_id INTEGER REFERENCES users (id) ON DELETE RESTRICT,
    -- machine.joined, terminal.opened, ...; `data` holds that action's fields.
    action TEXT NOT NULL,
    data TEXT NOT NULL DEFAULT '{}' CHECK (JSON_VALID(data) AND JSON_TYPE(data) = 'object'),
    ip TEXT,
    created_at INTEGER NOT NULL,
    -- A user actor names the user; an agent actor is the event's machine.
    CHECK ((actor_kind = 'user') = (actor_user_id IS NOT NULL)),
    CHECK (actor_kind <> 'agent' OR machine_id IS NOT NULL)
) STRICT;

CREATE INDEX activity_events_team ON activity_events (team_id, created_at);
CREATE INDEX activity_events_machine ON activity_events (machine_id, created_at);

CREATE TABLE notifications (
    id INTEGER PRIMARY KEY,
    uuid BLOB NOT NULL UNIQUE CHECK (LENGTH(uuid) = 16),
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    activity_event_id INTEGER REFERENCES activity_events (id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    body TEXT,
    -- In-app path, e.g. /pools/<uuid>/machines/<uuid>.
    link TEXT,
    read_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX notifications_user ON notifications (user_id, read_at);
