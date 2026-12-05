# Deploying intf

intf is one binary. The UI, the agent binaries and the default config are built into it,
so a deploy is that file plus a few environment variables. Where it runs (your laptop, a
droplet, bare metal, App Platform) is an ops choice and never changes the code.

**One instance for now.** Run exactly one panel per database. More instances will need a
remote Postgres as the single source of truth (see `.tinker/phase2/cluster.md` in the
repository); SQLite never supports more than one.

## Building

```sh
make release    # UI + agents + panel → target/x86_64-unknown-linux-musl/release/intf
```

`make release` builds the UI (`make fe-build`) and the Linux agents (`make agents`) first, so
the binary carries them. Add the Mac agent with `make agent-mac` before it, on a Mac. The
result is a static Linux x86_64 binary (about 35 MB).

## Configuration

Everything that differs per install comes from the environment. A `config/` folder next to
the binary, if present, replaces the built-in config (useful in a checkout; not needed in a
deploy).

| Variable | Example | Notes |
|---|---|---|
| `APP_ENV` | `production` | JSON logs, HSTS, trusted proxy `127.0.0.1` |
| `APP_URL` | `https://intf.example.com` | Where people reach the panel. Passkeys are bound to its host: changing it later invalidates them. |
| `APP_KEY` | `openssl rand -base64 32` | Encrypts secrets at rest and signs cookies. **Back it up** (see below). |
| `DATABASE_URL` | `sqlite:///var/lib/intf/intf.db` or `postgres://…` | Picks the database |
| `PORT` | `8080` | Set by platforms: listen on `0.0.0.0:$PORT` |
| `SERVER_HOST`, `SERVER_PORT` | `127.0.0.1`, `3000` | Listen address (win over `PORT`). The older `INTF_ADDR=127.0.0.1:3000` still works; these win over it. |
| `TRUSTED_PROXY` | `127.0.0.1/32` | The proxy whose `X-Forwarded-For` is believed (production config) |
| `LOG_FORMAT` | `json` | `text` (or `pretty`) for a terminal |
| `RUST_LOG` or `LOG_LEVEL` | `info,intf=debug` | Log filter (`RUST_LOG` wins) |
| `MAIL_URL` | `smtps://user:pass@smtp.example.com` | Defaults to logging mail |
| `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` | `noreply@example.com`, `intf` | The sender. The older `MAIL_FROM="intf <noreply@example.com>"` still works; these win. |
| `SESSION_LIFETIME`, `SESSION_COOKIE`, `SESSION_SAME_SITE`, `SESSION_SECURE_COOKIE` | `20160`, `intf_session`, `lax`, `true` | Session cookie (lifetime in minutes) |
| `DB_MAX_CONNECTIONS` | `8` | Database pool size |
| `INTF_BACKUP_DIR`, `INTF_BACKUP_AT` | `/var/lib/intf/backups`, `03:00` | SQLite backups (UTC; empty `AT` turns them off) |
| `BACKUP_S3_*` | see below | Optional upload of each backup |

`intf config:show` prints the resolved config with secrets redacted.

### Migrations

`intf migrate` runs the migrations in `database/migrations` and records them in Laravel's
`migrations` table; `intf migrate:status` lists them. It doesn't ask before running in
production, so a deploy can run it unattended (`--force` is accepted too). A database made
before these (v0.2.0 and the builds after it, tracked in sqlx's `_sqlx_migrations`) is upgraded
in the same run: first the old migrations it's missing, then the first Laravel migration is
recorded as run. `_sqlx_migrations` stays in place.

### Rotating `APP_KEY`

`APP_KEY` is the newest key and `APP_PREVIOUS_KEYS` the older ones, comma-separated (as
Laravel names them; a comma list in `APP_KEY`, newest first, still works). New data is written
with `APP_KEY`; data written with an older one still opens while that key stays listed.

1. Generate a key: `openssl rand -base64 32`.
2. Make it `APP_KEY` and move the old one to `APP_PREVIOUS_KEYS`, and restart.
3. Keep the old key in the list: two-factor secrets sealed with it are only re-sealed when
   their owner sets two-factor up again. Remove it once nobody depends on it (or accept that
   those people set two-factor up again).

Losing `APP_KEY` signs everyone out and makes encrypted secrets unreadable. Keep a copy
with your backups.

## Local development

```sh
make key   # once: an APP_KEY in .env
make up    # Vite and the panel together; Ctrl-C stops both
```

The checkout's `config/` and `public/` folders are read from disk, so edits show up on
restart (UI changes live, through Vite).

## A droplet or bare metal (systemd + Caddy)

```sh
make deploy HOST=203.0.113.10 DOMAIN=intf.example.com
```

Point the domain's DNS (an `A` record) at the server first: Caddy gets the HTTPS
certificate on the first request. `make deploy` builds the release and runs
`scripts/deploy.sh`, which, over ssh as root:

1. copies the binary to `/usr/local/bin/intf`;
2. creates the `intf` user and `/var/lib/intf` (database and backups, mode 0700);
3. writes `/etc/intf/env` once (a new `APP_KEY` among it; later runs keep the file);
4. installs a systemd service that runs `intf migrate`, then `intf serve`;
5. installs Caddy and a Caddyfile that proxies `DOMAIN` to `127.0.0.1:3000`;
6. restarts intf and checks `/health/ready`.

Run it again to upgrade: the binary is replaced, the data and `/etc/intf/env` stay, and
SIGTERM lets open requests finish while agents reconnect.

To use Postgres instead of SQLite on a server, set `DATABASE_URL=postgres://…` in
`/etc/intf/env` and restart; nothing else changes.

The hub machine (often the same droplet) also needs UDP 51820 open for WireGuard.

### Backups (SQLite)

Every day at `INTF_BACKUP_AT` (03:00 UTC by default), the running panel writes a consistent
copy (`VACUUM INTO`) to `INTF_BACKUP_DIR` and keeps the newest 7. `intf backup` makes one
now. To also upload each one to an S3-compatible bucket (DO Spaces, R2, MinIO, …), set:

```sh
BACKUP_S3_ENDPOINT=https://ams3.digitaloceanspaces.com
BACKUP_S3_REGION=ams3
BACKUP_S3_BUCKET=my-intf-backups
BACKUP_S3_PREFIX=intf/            # optional
BACKUP_S3_ACCESS_KEY=…
BACKUP_S3_SECRET_KEY=…
```

A bucket without the rest stops the panel at startup with a clear message.

### Restoring

On the server (or a fresh one, after `make deploy` to it):

```sh
systemctl stop intf
sudo -u intf env $(cat /etc/intf/env | xargs) intf restore /var/lib/intf/backups/intf-….db
systemctl start intf
```

`intf restore` refuses while a panel is running on the database, checks the backup with
SQLite's integrity check, keeps the current database as `<file>.before-restore`, and puts
the backup in place. On a new server, copy the old server's `APP_KEY` into
`/etc/intf/env` first, and point DNS at the new server: the agents reconnect to the name.

### Postgres

Use the database's own backups: Managed Postgres keeps daily backups and point-in-time
recovery; on your own server, a `pg_dump` systemd timer. `intf backup` is for SQLite only.

## App Platform (Managed Postgres)

App Platform has no persistent disk, so it needs Postgres. One instance.

- **Database:** a Managed Postgres 18 cluster attached to the app; `DATABASE_URL` from it.
- **Pre-deploy job:** `intf migrate`.
- **Run command:** `intf serve` (listens on `$PORT`).
- **Health check:** HTTP `/health/ready`.
- **Env:** `APP_ENV=production`, `APP_URL=https://<your domain>`, `APP_KEY` (encrypted),
  `TRUSTED_PROXY=10.0.0.0/8` (App Platform's load balancers reach the app from private
  addresses and set `X-Forwarded-For`; check the range in your app's logs before
  trusting it).
- **Deploys:** App Platform runs the old and new instance side by side for a moment. That
  overlap is safe: jobs claim their work in the database, and agents on the draining
  instance reconnect to the new one within a few seconds.

### Shipping the image

App Platform runs images, so the release binary is packaged in one: a distroless static
base (CA certificates, a non-root user, no shell) plus `/intf`. Nothing is built inside the
image.

```sh
doctl registry login
make image IMAGE=registry.digitalocean.com/<registry>/intf:$(git rev-parse --short HEAD)
docker push registry.digitalocean.com/<registry>/intf:<tag>
```

### App spec

```yaml
name: intf
services:
  - name: panel
    image:
      registry_type: DOCR
      repository: intf
      tag: "<tag>"
    instance_count: 1            # one instance for now
    http_port: 8080
    health_check:
      http_path: /health/ready
    envs:
      - key: APP_URL
        value: https://intf.example.com
      - key: APP_KEY
        type: SECRET
        value: "<openssl rand -base64 32>"
      - key: DATABASE_URL
        scope: RUN_TIME
        value: ${db.DATABASE_URL}
      - key: TRUSTED_PROXY
        value: 10.0.0.0/8
jobs:
  - name: migrate
    kind: PRE_DEPLOY
    image:
      registry_type: DOCR
      repository: intf
      tag: "<tag>"
    run_command: /intf migrate
    envs:
      - key: APP_KEY
        type: SECRET
        value: "<the same key>"
      - key: DATABASE_URL
        value: ${db.DATABASE_URL}
databases:
  - name: db
    engine: PG
    version: "18"
    production: true
    cluster_name: intf-db
```

To deploy a new version, push an image with a new tag and change `tag` in both places
(or use `doctl apps update`). The pre-deploy job migrates before the new instance starts;
the old one drains on SIGTERM while agents move over.
