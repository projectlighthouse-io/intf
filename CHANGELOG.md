# Changelog

All notable changes to this project are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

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
