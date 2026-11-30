-- Append-only activity log (Activity page, audit trail) and the in-app notification feed.

create table activity_events (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    team_id integer not null references teams (id) on delete restrict,
    pool_id integer references pools (id) on delete restrict,
    machine_id integer references machines (id) on delete restrict,
    actor_kind text not null check (actor_kind in ('user', 'agent', 'system')),
    actor_user_id integer references users (id) on delete restrict,
    -- machine.joined, terminal.opened, ...; `data` holds that action's fields.
    action text not null,
    data text not null default '{}' check (json_valid(data) and json_type(data) = 'object'),
    ip text,
    created_at integer not null,
    -- A user actor names the user; an agent actor is the event's machine.
    check ((actor_kind = 'user') = (actor_user_id is not null)),
    check (actor_kind <> 'agent' or machine_id is not null)
) strict;

create index activity_events_team on activity_events (team_id, created_at);
create index activity_events_machine on activity_events (machine_id, created_at);

create table notifications (
    id integer primary key,
    uuid blob not null unique check (length(uuid) = 16),
    user_id integer not null references users (id) on delete restrict,
    activity_event_id integer references activity_events (id) on delete restrict,
    title text not null,
    body text,
    -- In-app path, e.g. /pools/<uuid>/machines/<uuid>.
    link text,
    read_at integer,
    created_at integer not null
) strict;

create index notifications_user on notifications (user_id, read_at);
