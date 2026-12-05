-- intf: the browsers (described as "Firefox on macOS") each person has signed in from, so
-- a sign-in from a new one can be pointed out.
CREATE TABLE known_devices (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    device TEXT NOT NULL CHECK (LENGTH(device) BETWEEN 1 AND 100),
    first_seen_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, device)
) STRICT;
