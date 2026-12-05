# Changelog

All notable changes to this project are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Upgrading

- Back up first, then run `intf migrate`: the panel refuses to start until the migrations
  below are applied. Signed-in browsers, teams and pools carry over (checked by upgrading a
  v0.2.0 database).
- One-way schema change (migration `20261203000001`): uuids are stored as text on SQLite, and
  every `created_at`/`updated_at` becomes a Laravel timestamp (ISO text on SQLite,
  `timestamp(6)` in UTC on Postgres). Existing rows are converted in place. v0.2.0 can't read
  the new schema: back up first (`intf backup` on SQLite, a dump on Postgres) and restore that
  backup to go back. The down migration restores the old shapes too (fractions of a second are
  dropped).
- Sessions move to Laravel's own `database` session driver and its `sessions` table (migration
  `20261204000100`, with a down migration). Signed-in browsers stay signed in: each live
  session row is converted in place, keeping its browser list entry; expired rows are dropped.
- Config loading moves off the toolkit: env vars are read the way Laravel reads them, and the
  `config/*.toml` files, `env(...)` values and `intf config:show` work as before. A few edge
  cases change:
  - `.env` is read from the working directory only, no longer from a parent directory.
  - An env var set to `null`, `empty`, `(null)` or `(empty)` counts as unset, like an empty one,
    and quotes around a value are removed.
  - Durations such as `"60s"`, `"15m"`, `"48h"` and `"14d"` read as before; months and years
    (`"1month"`, `"1y"`) are refused, since they have no fixed length.
  - Only TOML config files are read: a `config/<APP_ENV>.yaml` or `.json` stops startup with a
    message to convert it.
- Env vars take Laravel for Rust's names where intf had its own; the old names keep working,
  and the Laravel name wins when both are set: `SERVER_HOST` + `SERVER_PORT` (was
  `INTF_ADDR`), `MAIL_FROM_ADDRESS` + `MAIL_FROM_NAME` (was `MAIL_FROM`), `APP_PREVIOUS_KEYS`
  (was a comma list in `APP_KEY`), `LOG_LEVEL` (when `RUST_LOG` is unset), and `LOG_FORMAT=text`
  (same as `pretty`). New, also Laravel's: `SESSION_LIFETIME` (minutes), `SESSION_COOKIE`,
  `SESSION_SAME_SITE`, `SESSION_SECURE_COOKIE` and `DB_MAX_CONNECTIONS`. `.env.example` lists
  them in Laravel's order, then intf's own.
- The log target for the panel is `intf` (was `server`): a `RUST_LOG` such as
  `info,server=debug` becomes `info,intf=debug`.
- Migrations move to Laravel's: `database/migrations/*.rs`, recorded in Laravel's `migrations`
  table (`intf migrate:status` lists them, `intf make:migration` adds one). The 33 sqlx
  migrations (`migrations/`, `migrations-pg/`) are replaced by one Laravel migration per table
  (or group of tables), written with Laravel's schema builder.
- **One-way schema conversion: back up first** (`intf backup` on SQLite, `pg_dump` on
  Postgres). On an existing database `intf migrate` first applies the sqlx migrations it's
  missing (kept in `database/legacy/` for this), then converts the schema to the builder's: it
  sets the old tables aside, creates every table as a new install does, copies all rows over
  (ids and id counters kept), and drops the old tables and `_sqlx_migrations`. The copy is one
  transaction; if it fails, nothing is copied and `intf migrate` can be run again. Afterwards
  the database is identical to a new install's. What changes in the schema: SQLite tables are
  no longer `STRICT` (types are the builder's: `varchar`, `datetime`, `tinyint(1)`), short
  text columns are `varchar(255)` on Postgres, and indexes, unique rules and foreign keys take
  Laravel's names (`<table>_<columns>_unique`, `..._index`, `..._foreign`). Every rule is kept
  (checks, uniques, foreign keys, case-insensitive emails, log search), except the 36-character
  length check on SQLite uuid columns. v0.2.0 and earlier builds can't use the converted
  database; to go back, restore the backup.
- Six tables keyed by a pair of columns get an `id` key (migration `20261204000200`, with a
  down migration): `known_devices`, `machine_labels`, `alert_states`, `agent_rollouts`,
  `machine_metrics`, `metric_rollups`. Their old key stays as a unique rule, so the same
  duplicates are refused; rows are kept and numbered in their old order.

### Changed

- The data layer runs on Laravel for Rust models instead of hand-written SQL: users and
  sign-in records, teams, two-factor, passkeys, pools, join tokens, machines, connections and
  mesh, metrics and logs, activity and notifications, alerts, access rules and agent
  rollouts. Hand-written SQL is left only where Laravel can't express a statement
  (`crates/store/RAW_SQL.md`) and in tooling (backup, migration checks, `secrets:reencrypt`).
  `crates/store/tests/sql_style.rs` fails if raw SQL appears anywhere else.
- Rate limits use Laravel's limiter. The limits in `rate_limits.*` mean the same, but sign-in,
  password confirmation, two-factor and passkey attempts come back one at a time: after the
  allowed tries are used up, one more is allowed per window instead of the whole allowance at
  once, and a burst across a window boundary can no longer double the count.
- intf no longer depends on the toolkit at runtime; its crates remain only in the tests that
  read data the toolkit wrote.
- The repository is laid out like a Laravel for Rust application: the panel is the root
  package (`intf`, formerly `crates/server`, package `server`), with `src/app.rs`,
  `src/routes/`, `src/console/` and `tests/` at the root. intf's libraries stay in `crates/`.
  Build with `cargo build -p intf` (or `--bin intf`, as before).

### Fixed

- Turning on two-factor saves the secret and the backup codes together, so it can't end up on
  without backup codes.
- A second two-factor setup started while one is confirmed no longer replaces the confirmed
  secret.

## [0.2.0] - 2026-12-03

### Upgrading

- Back up first. Sign-ins carry over: a browser signed in before the upgrade stays signed in
  (its old session or "remember me" cookie is accepted once and replaced), passkeys and
  authenticator codes keep working, and trusted browsers stay trusted.
- Then run `intf secrets:reencrypt` (SQLite backs itself up first; on Postgres take a dump, then
  add `--backed-up`). It rewrites stored secrets (two-factor secrets, alert channel settings)
  in the new encryption format. The panel reads both formats, so this can wait, but do it before
  relying on the new format only.
- Rolling back means restoring that backup: the previous version can't read values written in
  the new format.
- Requires Rust 1.99 to build (pinned in `rust-toolchain.toml`).

### Changed

- The panel runs on [Laravel for Rust](https://laravel.com/rust) 0.1.2 instead of the in-house
  toolkit: routing, sessions, CSRF, sign-in, Inertia, validation, mail and the CLI. The UI, the
  URLs, the database tables and the agent protocol are unchanged.
- Teams, two-factor sign-in and passkeys moved into intf (`crates/identity`), on the same tables
  and stored formats.
- New passwords are at most 72 bytes (bcrypt's limit). Existing longer passwords still sign in.
  Passwords move from argon2 to bcrypt at each user's next sign-in.
- Mail: SMTP is intf's own transport inside Laravel's mailer; `MAIL_URL` and `MAIL_FROM` are
  unchanged.
- The "remember me" cookie is named `remember_web`.
- Health checks (`/up`, `/health/*`) no longer set cookies.

### Security

- Connecting a new GitHub or Google account while signed in needs a recent password (or
  passkey) confirmation, and no longer counts as one: a stolen session could otherwise attach
  its own provider account and reach sudo mode.
- Password confirmation and password changes are rate limited like sign-in.
- A password reset always signs out every other session.
- Signing in with GitHub or Google only joins an existing account by email when that account's
  email is verified.

### Added

- The agent Updates page (settings, "Agent updates"): each machine's agent version and rollout
  step, which builds are signed, and a button to start a rollout.
- `intf secrets:reencrypt` (see Upgrading).
- Maintenance windows per machine: until a time or until ended, with a note. No alert opens,
  closes or fires while one lasts. "Isolate" keeps only the machine's link to the hub (its
  firewall accepts only the hub; every other machine stops accepting it). A badge shows on the
  machine page, the overview and the network map.
- Restart a machine's agent (WireGuard stays up) or reboot the machine: owners and admins, in
  sudo mode, with the machine's name typed back.
- Agent self-update, groundwork: agents verify a release's SHA-256 and its ed25519 signature
  against the key built into them (`crates/agent/release.pub`), swap their binary, and roll back
  if the new one doesn't reach the panel within 60 s. The panel rolls a version out one machine
  at a time, the hub last, and stops at the first machine that doesn't come back. Not usable
  yet: no release key is set (agents refuse every update), and the Updates page isn't built.
- Metrics history: network traffic per machine, minute rollups kept 14 days and hour rollups a
  year (raw samples now 48 hours). The machine page charts CPU, memory and network in/out over
  1 hour, 24 hours, 7 days or 30 days, as plain SVG.
- Logs: per machine, ship journald units (Linux) or files under allowed directories
  (`INTF_LOG_PATHS` on the machine; `/var/log` by default, plus the usual Homebrew and Library
  folders on a Mac). The agent spools while the panel is away and drops (counting) rather than
  falling behind. Lines are full-text searchable (FTS5 on SQLite, `tsvector` on Postgres) and
  kept per pool for N days (pool settings, 7 by default). The machine page shows them with
  search, level, time range and a live tail.
- `[agents] log_lines_per_minute` caps each machine's log volume (6000 by default); the rest is
  dropped and counted on the source.
- Alerts. Per pool: machine offline (after N minutes without a heartbeat) and back online,
  hub unreachable, link down, firewall failed, CPU/memory/disk over a threshold for N minutes,
  join failed, new machine joined, and agent outdated. Each fires once when it starts and once
  when it ends.
- Alert channels: email, Discord, Slack, ntfy and a generic webhook (JSON, signed: verify
  `X-Intf-Signature: sha256=<hex>` = HMAC-SHA256 of `"<X-Intf-Timestamp>.<body>"` with the
  channel's `whsec_…` secret, shown once). Channel settings are encrypted with `APP_KEY`.
  "Send test" on each channel. HTTP channels may only reach public addresses; set
  `[alerts] allow_private_targets = true` to post to a local test server.
- Deliveries go through a queue with retries (30 s, doubling, six tries); the Alerts page shows
  what failed and why.
- The bell: a panel with the latest notifications, mark read, and a notifications page. Alerts
  that are on always reach the bell of everyone in the team.
- The activity feed says which channels an offline or back-online alert went to, and points
  out sign-ins from a browser the person hadn't used before (also sent to their bell).
- `[rate_limits] alert_test` limits "Send test" (default 5 per minute per user).
- Access rules (zero trust). A pool either allows all mesh traffic (the default, and what
  existing pools keep) or runs default-deny, where only traffic a rule allows gets through.
  Rules allow only, have no order, and go from any machine, one machine or a label to the
  same, for TCP, UDP, ICMP or any protocol, on ports or port ranges.
- Each machine enforces its own inbound rules on the mesh interface: nftables on Linux (its
  own `inet intf` table, replaced in one transaction), a pf anchor (`com.apple/intf`) on a Mac.
  Replies to a machine's own connections always get back in; everything else is dropped and
  counted. A machine that can't apply its rules takes its mesh down (fails closed) and reports
  why. On a Mac pf must already be on (`sudo pfctl -E`); intf doesn't switch it on.
- A Rules tab per pool: add, edit and delete rules, a "can A reach B on port P?" checker, each
  machine's firewall state and dropped packets, and the default-deny switch (sudo mode, after
  showing which machines would be cut off from each other).
- The network map greys out links no rule lets traffic use and shows dropped packets.
- Rule changes and default-deny switches are in the activity log, under Security.
- Every page bound to real data: shared props (user, team, pools, commit, panel host,
  command palette), pool overview (capacity, mesh health, machines, links, offline
  machines), network map, and the activity feed with filters and "load older".
- Add machine: a one-time install command per page, labels set from the page, live join
  progress, and joined / join-failed pages with retry and dismiss.
- `GET /install.sh`: installs the agent from the panel, joins, and runs it under systemd
  (Linux, Raspberry Pi) or launchd (macOS).
- macOS WireGuard driver (`--driver macos`), using `wireguard-go` and `wg`.
- 403, 404 and 500 responses render the error page, with the same status.
- The UI's prop types in `resources/js/types/` are generated from the Rust structs with
  ts-rs (`make types`).
- A README.
- `make key` puts an `APP_KEY` in `.env` (keeping an existing one unless `FORCE=1`), and
  `make up` runs Vite and the panel in one terminal.
- `accounts.min_password_length` sets the shortest password: 12 by default, 8 in
  development.
- Page changes fade and slide the content area (View Transitions); off when the system
  asks for reduced motion.

- `make agents` cross-compiles static Linux agents (amd64, arm64) with cargo-zigbuild and
  `make agent-mac` builds the Mac one, into `public/agent/<os>-<arch>/` with a sha256 that
  `install.sh` checks before installing.
- Macs report CPU, load, memory, disk and OS facts (through `sysctl`, `vm_stat`, `iostat`
  and `df`).
- "Back online" says how long the machine was offline, counted from its last heartbeat.
- `config/tunnel.toml` (`APP_ENV=tunnel`): the panel behind a cloudflared quick tunnel.
- Machines report swap and uptime (boot time); the machine page shows both.
- The overview, network map and machine pages refresh their live data every 10 s.
- Ping shows each reply as it arrives.
- The pool's activity shows the team's sign-ins, sign-outs, two-factor, passkey and API token events
  (under Security). Signing out is logged.
- `intf serve` refuses to start while migrations are pending.
- A test checks that SQL keywords and functions are uppercase in migrations and Rust (`sql_style`).
- Postgres: `DATABASE_URL=postgres://…` runs the panel on Postgres (`migrations-pg/`). The store
  and server test suites run on both (`make test-pg`).
- One binary: the UI build, the agent binaries and the config are embedded; a `config/` folder
  on disk still wins in a checkout.
- `intf backup` / `intf restore` and a daily SQLite backup inside `intf serve`, kept N deep, with an
  optional upload to an S3-compatible bucket (`BACKUP_S3_*`).
- `/health/live` and `/health/ready`; `intf serve` drains on SIGTERM (ready turns 503, agents are sent
  to reconnect, open requests get `server.drain_grace`).
- Listens on `$PORT` when a platform sets it.
- `make release` (static Linux binary) and `make deploy HOST=… DOMAIN=…` (systemd + Caddy);
  `docs/deploy.md`; `config/production.toml` (JSON logs, HSTS, `TRUSTED_PROXY`).

### Changed

- Raw metric samples are kept 48 hours (`[agents] metrics_retention`, was 7 days); rollups keep
  the history.
- SQL style: keywords and functions uppercase, identifiers lowercase, one clause per line in multi-line
  queries. Existing migrations were rewritten (case only); databases from before need their recorded
  checksums refreshed (`.tinker/rechecksum.py`) or `make db-reset`.
- A join that gets no WireGuard handshake with the hub fails within 30 s with "UDP to the
  hub is blocked", on the machine and on the page. `install.sh` still installs the service
  (exit code 3), so the machine comes online by itself on a network that lets UDP through.
- Unknown URLs render the error page.
- Metrics a machine doesn't report show "—" instead of 0.
- The Terminal button and palette entry are hidden from team members.
- Back from a join result no longer bounces forward to it.
- Only the hub listens on the pool's fixed WireGuard port; other machines keep whatever port they got, so
  another program on 51820 (e.g. OrbStack forwarding a VM's) doesn't block them.
- CPU shows to two decimals under 1% and one under 10%; charts average an hour into 24 points and rest
  on a shared floor with the disk bar.
- Add machine starts over (new command, empty form) once a join's result has been shown.
- The install command allows terminals for the user who runs it (`INTF_TERMINAL_USERS=$(whoami)`).
- A removed machine's links no longer show.
- After a panel restart, machines aren't marked offline for the panel's own downtime.
- Agents, terminals, pings, background jobs and rate limits go through `Bus`, `Lease` and
  `RateLimiter` seams (in-process implementations, each with a contract test suite), so more
  panel instances can be added later without changing callers.
- A ping with no answer ends with every packet lost even across a panel restart (the agent watch
  ends it), and only the machine it was sent to can answer it.
- A terminal whose browser falls too far behind ends instead of silently dropping output.

### Fixed

- A second `intf serve` on the same SQLite file now refuses to start instead of sharing it.
- Agents ping the panel every 20 s (proxies with a 60 s idle timeout no longer cut them) and
  reconnect with jitter.
- A stalled join is failed once even when two instances overlap; a ping the agent never answers
  ends as lost instead of running forever.
- macOS: the agent addressed `wireguard-go`'s interface by an alias `wg` doesn't know, and started a new
  `wireguard-go` on every config change.
- macOS `sh` under sudo misread `install.sh` (non-ASCII text).
- A failed WireGuard start after joining no longer loses the agent's identity.
- Web terminals showed no output (binary frames read as an empty Blob).
- Ping results never appeared, and the source dropdown went blank after a ping.
- The machine page's details overflowed their card; peer notes and byte counts were wrong on spokes.
- Backup codes overflowed their notice; icon dots didn't draw.
- A terminal's end was logged twice.
- Web terminals are for team owners and admins only.
- Logs are coloured only when written to a terminal.
- Every element sizes with `border-box`, which fixes the account menu overflowing.
- Join tokens, agent credentials and terminal data print as `[redacted]` in debug output;
  every agent message, in both directions, is traced.

- Cargo workspace with `server`, `domain`, `store`, `wg` and `agent` crates, built on the
  toolkit pinned to a single commit.
- Pinned Rust toolchain, rustfmt config, workspace lints (`unsafe_code` forbidden) and a
  Makefile (`dev`, `fmt`, `lint`, `test`, `check`, `migrate`, `db-reset`).
- Typed config loaded from `config/default.toml`, with `config/<APP_ENV>.toml` overrides and
  secrets read only from env vars. `intf config:show` prints it with secrets redacted.
- Startup checks: the app refuses to start with a missing or malformed `APP_KEY`, or without a
  rate limit for every feature.
- SQLite with WAL, foreign keys, a busy timeout and `synchronous = NORMAL` on every connection.
  `intf migrate` runs migrations.
- `GET /up` health check, which also checks the database.
- A request id on every request (kept from a proxy when well formed), a tracing span per
  request and one log line per response. Logs can be pretty or JSON.
- Security headers on every response, including 404s: CSP, `X-Content-Type-Options`,
  `X-Frame-Options`, `Referrer-Policy`, `Cross-Origin-Opener-Policy`, `Permissions-Policy`,
  and HSTS when `server.hsts` is on.
- Rate limits configured per feature (login, two-factor, register, password reset, join,
  agent connect, ping, terminal open, API), each counted by IP, email, user, machine or token.
  Requests over a limit get `429` with `Retry-After`.
- Client IP resolution through `server.trusted_proxies` using `X-Forwarded-For`.
- Relaxed rate limits in the development config so local work isn't locked out.
- AGPL-3.0-only license.
- Database schema: toolkit tables for accounts, sessions, two-factor, passkeys, social sign-in
  and teams (emails compared case-insensitively), plus intf's own tables for pools, machines
  (presence, facts, labels), join tokens and attempts, mesh links, metrics, agent connections,
  pings, terminal sessions, activity and notifications. Foreign keys never cascade.
- Domain types for every intf table, with checked values (slugs, WireGuard keys, networks).
- SQLite stores for pools (non-overlapping network slices per team), machines (address
  allocation, presence, offline detection, facts), join tokens (spent atomically; revoked,
  expired and deleted-pool tokens refused with a reason), join attempts and the activity log.
- Accounts: sign-up (open only for the first account unless `[accounts] registration_open`),
  sign-in with "keep me signed in", sign-out, email verification, forgotten-password reset
  (optionally signing out everywhere else), name and email changes, password changes, and a
  list of signed-in browsers that can be signed out.
- Sudo mode: changing the email, two-factor, passkeys, API tokens or signed-in sessions asks
  for the password (or a passkey) again within 15 minutes.
- Two-factor sign-in with an authenticator app, one-time backup codes and "trust this browser".
- Passkeys: passwordless sign-in, a passkey as the second factor, and adding, renaming and
  removing passkeys.
- Sign-in with GitHub or Google, off unless configured; only verified emails link to accounts,
  and two-factor still applies.
- Teams: create one, pick one, switch between them. There are no personal teams.
- API tokens with scopes, shown once and stored only as a hash.
- Account actions (sign-in, password, two-factor, passkeys, tokens, team created) are written to
  the current team's activity log.
- Sessions, CSRF protection and Inertia responses. One `server.secure_cookies` switch marks
  every cookie `Secure`.
- Toolkit layers (login throttling, the device list) see the real client IP behind a trusted proxy.
- Pools: create one (the next free /24 of the team's range, or a private IPv4 network you pick,
  never overlapping another pool), view it, change its name, description, WireGuard port and
  keepalive, pick a hub (it needs a public IP), and delete it once it has no machines.
- Join tokens: single use or reusable, expiring from 15 minutes to 7 days, with labels for the
  machines that join. The secret is shown once and stored as a hash; tokens can be revoked.
- Pool pages are open only to members of the pool's team (others get "not found"); creating,
  changing and deleting pools and tokens is for owners and admins.
- Pool and token changes are written to the activity log.
- The agent (`intf-agent`): `join` makes a WireGuard key on the machine (the private key never
  leaves it), joins with a token over a TLS WebSocket and gets a per-machine credential; `run`
  keeps one connection to the control plane, applies the WireGuard config it is sent and
  reports a heartbeat. The WireGuard backend is a driver chosen in config: `linux` (kernel
  WireGuard through `ip` and `wg`) or `fake` (for tests; never in production).
- Joining records each step (connected, keys, address, peers, handshake). The first machine
  with a public IP becomes the pool's hub; machines behind NAT peer with it and the hub
  forwards between them. Refusals say why and how to fix it, and are checked before a token
  use is spent.
- Machines come online when their agent reports in (and, for machines behind NAT, has shaken
  hands with the hub), go offline after a minute without a heartbeat, and a join that never
  shakes hands fails after two minutes. All of it lands in the activity log.
- Machine pages: status, resources (CPU, memory, disk, temperature over the last hour), peers,
  hub, labels and note. Rename a machine, change its labels, make it the hub, or remove it
  (its agent is told to stop and its credential stops working).
- Ping a machine over the mesh from another machine; each reply is shown and the link's
  latency is kept.
- Web terminal: a shell on a machine in the browser, as a Unix user the machine allows
  (`INTF_TERMINAL_USERS` on the agent; empty keeps terminals off). Opening one asks for the
  password again; only the panel's own pages can attach to it; it closes after 15 idle
  minutes. Who opened it, where, as whom and how it ended are logged, never what was typed.
- Agents report load every heartbeat; samples are kept for 7 days. The hub's view of each
  machine keeps the pool's mesh links (traffic, last handshake) current.
- The agent's `--driver` (`INTF_DRIVER`) now covers everything it does to the machine:
  WireGuard, ping, terminals and metrics. `fake` touches nothing.
- The web UI (Vue 3 + Inertia, built with Deno and Vite): `make fe-dev` for the dev server,
  `make fe-build` for production assets, `make fe-preview` for every page with sample data,
  `make fe-check` and `make fe-test`. The server serves the build and its asset version, so
  open tabs reload after a deploy.
- New pages in the same style: change password, two-factor setup and settings, confirm it's
  you, add a passkey, create an API token, create and pick a team, create a pool.
- Sign in with a passkey from the login page; a passkey or a backup code on the two-factor
  check.
