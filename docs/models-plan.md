# Models plan

Branch `models/laravel` from `master` @ `d69cb2f` (v0.2.0, the Laravel for Rust migration merged). Merge into `master` when every gate is green.

Goal: every table intf owns is a `#[model]` (Laravel for Rust 0.1.2). Raw `sqlx::query*` is gone from `store` and `server` except on a short, written allowlist. 192 raw query call sites at the start.

## Status at the start (what the migration already did)
- Laravel reads our database settings and owns the one pool (`database::laravel_connection` / `database::pool`); `store::SqlStore` runs on that pool.
- Every task, command, request and WebSocket runs inside a Laravel context (`laravel::task::spawn`; a lint test keeps `tokio::spawn` out of `server`). This was the old step 0.5.
- Auth is Laravel's session guard over our `users` table (`server::guard`); sessions are Laravel's, stored in our own `sessions` table by the `intf` driver (`server::session_store`), so `sessions` is ours but not modelled (its format is Laravel's session payload).
- Teams, two-factor and passkeys live in `crates/identity` with their own SQL over the same tables.
- **New constraint:** Laravel's database calls (and so models) panic outside an application context. `crates/store/tests` run on a bare sqlx pool today; step 0 moves them into a Laravel application (one per test), on SQLite and Postgres.

## Ground rules
1. **The store traits stay.** `domain::store` (17 traits, 114 methods) is the contract. Models live inside `store` and are private to it. Handlers, `agent`, `proto` and the ts-rs types don't change.
2. **Domain types stay.** A model is a row; `domain::Machine` and the rest are what the app uses. Each model gets `impl From<MachineRow> for domain::Machine` (or `TryFrom` where it validates), which keeps `Serialize` and ts-rs off the models.
3. **Schema changes only for Laravel's conventions** (see Decisions): uuids stored as text, and Laravel-managed `created_at`/`updated_at`. Otherwise models map onto the existing tables (`#[model(table = "..")]`, `#[column("..")]`, `#[key]` where names differ). Migrations stay sqlx `.up/.down.sql`.
4. **Both databases, every commit.** Store tests run on SQLite and Postgres for every table converted.
5. **One table group per commit.** The store tests for that group pass before and after, unchanged. Changing a test means the behaviour changed: stop and look.

## What Laravel for Rust 0.1 gives, and what it doesn't
| Need | In 0.1 | Our answer |
|---|---|---|
| Table name, column rename, custom key | `#[model(table)]`, `#[column]`, `#[key]` | Use them |
| Typed ids (`PoolId`, `MachineUuid`, ...) | `db::Newtype` | Derive it on the `domain::ids` types |
| Enums in columns | `#[derive(Enum)]` | Derive it on the domain enums |
| JSON columns | `db::Json` | Use it (no floats inside tagged enums: see docs/json.md) |
| Relations | `HasMany`, `BelongsTo`, `HasOne`, many-to-many, morphs | For loading, not for scoping |
| Public route keys | `#[model(route_key = "uuid")]` | Pools, machines, tokens, rules |
| Lifecycle hooks | `#[model(hooks)]` | **Not** for activity events; keep those explicit |
| Soft deletes | schema helper only | One `alive()` filter per model with `deleted_at`, used by every query |
| Upserts | `db::excluded` | Use it; check the SQL on both drivers |
| Tenant scoping | none | Every lookup by uuid filters by its parent; keep the "another team's uuid is NotFound" tests |

Check each "Use it" against the crate's tests (`tests/models.rs`, `model_relations.rs`, `model_users.rs`, `database_*.rs`) before relying on it.

## Tables
42 tables in `migrations/`. 34 are modelled; `sessions` (Laravel's payload, our driver), `teams`, `team_members`, `team_invitations`, `passkeys`, `totp_secrets`, `backup_codes`, `trusted_devices` are not (identity owns them; `organizations`/`organization_members`/`team_invitations` are unused).

| Wave | Tables | Store module | Notes |
|---|---|---|---|
| 0 | none | none | Harness, newtypes, enums, row→domain mapping |
| 1 | `instance_settings`, `api_tokens`, `known_devices` | lib, `server/api_tokens.rs` | Small. Prove the pattern |
| 2 | `users`, `email_verifications`, `password_resets`, `social_accounts` | `server/users.rs`, `server/social.rs` | `users` already backs Laravel auth (`server::guard`) |
| 3 | `organizations`, `organization_members` | — | Unused by intf: skip unless something reads them |
| 4 | `pools`, `join_tokens`, `join_attempts` | pools, join | Route key = uuid. Join attempts change step state: transaction |
| 5 | `machines`, `machine_presence`, `machine_facts`, `machine_labels` | machines | The big one. Presence is an upsert on every heartbeat |
| 6 | `agent_connections`, `mesh_links`, `ping_runs`, `terminal_sessions` | connections, mesh | Machine pairs: two `BelongsTo<Machine>` |
| 7 | `activity_events`, `notifications` | activity | |
| 8 | `alert_channels`, `alert_rules`, `alert_rule_channels`, `alert_states`, `alert_deliveries` | alerts | Many-to-many rules ↔ channels |
| 9 | `access_rules`, `firewall_states` | access | |
| 10 | `machine_metrics`, `metric_rollups`, `log_sources`, `log_lines` | mesh/metrics, logs | Hot write paths. Measure |
| 11 | `agent_rollouts` | rollouts | Newest code; last so it picks up every pattern |

## Steps
### 0. Baseline and harness
- Record the baseline: `cargo test --workspace` (SQLite) and `TEST_DATABASE_URL=postgres://intf@127.0.0.1:5432/intf_test cargo test -p server -p store -p identity` (Postgres). At v0.2.0: 454 and 360 passed.
- Store tests inside a Laravel application (built like `server::framework` builds it, with the test's database), on SQLite and Postgres, so models work in them.
- A query-count helper in `store/tests/common` (statements per call), and a recorded count per store method: the N+1 guard.
- Timings for the wave-10 hot paths (presence upsert, metric insert, rollup, log append; 10k rows each, both databases).
### 1. Foundations (wave 0)
- `db::Newtype` on every `domain::ids` type, `#[derive(Enum)]` on stored enums, `db::Json` for JSON columns (derives straight in `domain`; `agent` doesn't depend on it).
- JSON test: a `db::Json` float inside a tagged enum fails to read back today (docs/json.md); a store test pins that, marked as the known restriction (no `#[ignore]`).
- `store/src/models/`, one file per table group, nothing exported outside the crate. An `alive()` filter for soft-deleted tables.
- Gate: builds on both drivers; no behaviour change.
### 1.5. Schema to Laravel's conventions (before wave 1)
See Decisions. One migration pair (SQLite and Postgres) that converts existing data in place; every uuid binding and every `created_at`/`updated_at` read and write in `store`, `server` and `crates/identity` follows it in the same commit series. Gate: both databases green, the v0.2.0 → branch upgrade test migrates a real database and everything reads back.

### 2. Waves 1–11, same recipe each
1. `#[model]` structs and relations. 2. `From`/`TryFrom` into domain types. 3. Rewrite the store methods (model queries; `transaction` where the old code had one). 4. Delete the replaced raw SQL. 5. The group's store tests on SQLite and Postgres, unchanged; statement count per method the same or lower. 6. Commit `models: <group>`.
- Wave 2: login, reset, verify, GitHub, 2FA, passkey still work; old password hashes verify.
- Wave 4: another team's uuid is NotFound for every lookup.
- Wave 5: heartbeat upsert stays one statement; machine list with presence and labels in a fixed number of queries.
- Wave 8: rule ↔ channel sync one transaction; delivery retries unchanged.
- Wave 10: within 10% of baseline timing, or the method goes on the allowlist with its raw SQL.
### 3. Allowlist and style test
- `store/RAW_SQL.md` lists each raw query that stays, with reason and timing.
- `sql_style.rs` checks only allowlisted queries, plus: no `sqlx::query` outside allowlisted functions. Gate: `rg 'sqlx::query' crates/` matches only the allowlist (identity's own SQL included in the list, or modelled later).
### 4. Test
- Both databases; count ≥ baseline; no `#[ignore]`; no store test changed except new ones.
- Query counts: none went up. Wave-10 timings within 10% or allowlisted.
- `deno task test`, `deno task build`; `make types` no diff.
- Upgrade test: v0.2.0 binary on a DB copy, then the branch binary; all data reads back, nothing migrates.
### 5. Merge
- Without squashing, one commit per wave. Tag, CHANGELOG.

## Risks
- 0.1 models API churn: models are private to `store`; pin `laravel-rust = "=0.1.2"`.
- No soft deletes or tenant scopes built in: a missed `alive()` or parent filter is a data leak; uuid-scoping tests must cover every lookup before wave 4.
- Hot paths: an ORM can add statements; the query-count and timing gates catch it.
- Big diff: eleven waves, each green alone; the work can pause after any wave.

## Step 0 and 1: done (branch `models-foundation`)

### Baseline (at `ab57be8`, before any change)
- `cargo test --workspace` (SQLite): **454 passed**, 0 failed.
- `TEST_DATABASE_URL=postgres://intf@127.0.0.1:5432/intf_test cargo test -p server -p store -p identity`: **360 passed**, 0 failed.

### Harness
- `crates/store/tests/common`: each test is `#[laravel::test(app = common::memory_app)]` (or `file_app` for the two concurrency tests). The factory builds a Laravel `Application` whose default connection (`test`) is the test's database: SQLite in memory (1 connection), a SQLite WAL file (8), or a fresh `intf_t_…` Postgres database (created on first use; Laravel connects lazily). `memory()`/`file()` take the store's pool from that connection (`native_pool`), migrate and seed. The body runs in the application's context; spawned tasks use `laravel::task::spawn`.
- `common::count(fut)`: statements a call sends, counted from sqlx's `sqlx::query` log events with a global `tracing` layer. Laravel's `db::listen` was not usable: it doesn't see native sqlx queries, which is all of the baseline. Counting is process-wide (SQLite logs from its worker thread), so exact counts need a test binary that counts one call at a time: `tests/query_counts.rs`.
- `crates/store/QUERY_COUNTS.md`: every one of the 114 store methods, both drivers, written by `INTF_WRITE_COUNTS=1 cargo test -p store --test query_counts` and checked (no count may go up) by the same test without the variable. Loops inside one transaction today (one statement per item): `add_machine`/`edit_machine` per label, `mark_stale_offline` per machine, `save_alert_rule` per channel, `alert_rules` per alert kind (11, every call), `notify` per user, `append_logs` per line, `start_rollout` per machine. No read method grows with rows.

### Hot-path timings (`INTF_BENCH=1 cargo test -p store --test hot_paths -- --nocapture`, debug build, M-series laptop, 10k rows each)
| Path | SQLite (WAL file) | Postgres (local) |
|---|---|---|
| presence upsert, 10k `record_presence` | 690–770 ms | ~10.0 s |
| metric insert, 10k `record_metric` | 880–970 ms | 8.6–14.7 s |
| minute rollup, one `roll_up` over 10k samples (200 rows) | ~15 ms | 7–17 ms |
| log append, 100 `append_logs` × 100 lines | 455–485 ms | ~1.5 s |

Postgres per-call writes are autocommit round trips and vary run to run; compare medians of a few runs.

### Foundations
- `laravel::Newtype` on the 18 internal ids (`domain::ids`) and `Timestamp`; `laravel::Enum` on the 19 enums stored in text columns (`SelectorKind` gained serde for it); `db::Json` on `JoinError` (`join_attempts.last_error`). The other JSON columns hold lists (`Vec<Label>`, `Vec<StepState>`, `Vec<PortRange>`, `Vec<String>`, `Vec<Option<f64>>`): use the `db::Json<Vec<_>>` wrapper type. `agent` doesn't depend on `domain`, so no feature gate.
- `crates/store/tests/columns.rs` checks them on both databases: ids/timestamps write, filter and read; every enum variant's serde name equals what sqlx stores; and pins two restrictions (below).
- `crates/store/src/models/mod.rs`: the conventions, `SoftDeletes` + `alive()` (tables with `deleted_at`: `pools`, `alert_channels`), `write_lock()`, `db()` error mapping.
- Worked example: `known_devices` (`models/known_devices.rs`); `ActivityStore::remember_device` runs on it. Store tests unchanged and green on both databases; statements 2 (SQLite) / 4 (Postgres), the same as before.

## Findings (Laravel for Rust 0.1.2)
1. **`instance_settings` has no code.** No store method or query reads or writes it, so there was nothing to switch. The worked example is `known_devices` instead (wave 1, one store method with a test). Model `instance_settings` when something uses it (`tests/columns.rs` already maps it: `#[key] key: String`, `db::Json` value).
2. **Public uuids can't be model columns on SQLite.** Laravel binds a `Uuid` as text on SQLite and reads it from text; our SQLite `uuid` columns are 16-byte BLOBs (STRICT). A filter by uuid silently matches nothing and reading one fails (`uuid_newtypes_miss_blob_uuids_on_sqlite` pins it); Postgres (native `UUID`) works. So the public ids did **not** get `Newtype`. Options for wave 2+: (a) keep uuid lookups/reads in raw SQL on the allowlist (models for everything else, selected without the `uuid` column); (b) a hand-written `Value`/`Decode` for the public ids that picks `Binary` on SQLite and `Uuid` on Postgres from the current default connection's driver (works, but relies on the conversion happening inside a context with one connection); (c) a schema change to text uuids on SQLite (breaks ground rule 3). Recommend (a) now, (b) as an experiment in wave 4.
3. **Internal ids can't be model keys.** `ModelKey` needs `Serialize + Display`; our ids are deliberately not `Serialize`. Keys stay `id: i64`; typed id fields elsewhere need `#[serde(skip)]` (a model derives `Serialize`).
4. **Composite keys:** a model has exactly one `#[key]`. `known_devices` (and later `machine_labels`, `alert_rule_channels`, ...) use one column as a stand-in key; never find/update/delete those by key.
5. **Timestamps:** a field named `created_at`/`updated_at` is stamped with Laravel's clock on create/update/upsert. Ours are unix seconds the store passes in (`now`), so name the fields otherwise and map with `#[column("updated_at")]`.
6. **Transactions:** Laravel begins deferred transactions (no `BEGIN IMMEDIATE`, no advisory lock). `models::write_lock` adds the Postgres advisory lock; on SQLite a read-then-write transaction must write first (or use `transaction_with_attempts`, which retries SQLite busy/snapshot errors). Every Laravel query inside the callback joins the transaction; raw sqlx queries don't, and on in-memory SQLite (one connection) mixing them hangs.
7. **Upserts:** model `upsert` needs at least one update column (no `DO NOTHING`) and gives conflicting rows a new `updated_at` if the model has that field. `insert_or_ignore` exists only on `db::table(..)`, and on SQLite it is `INSERT OR IGNORE`, which also skips rows that fail a CHECK or NOT NULL (Postgres's `ON CONFLICT DO NOTHING` only skips unique conflicts). Use it only where nothing but the unique key can fail. Check `db::excluded` upserts (presence) on both drivers in wave 5.
8. **`create!` reads the row back** (`RETURNING *`): with a `db::Json` float in a tagged enum the insert succeeds and the create then fails (`json_floats_in_tagged_enums_dont_read_back`).
9. **Soft deletes:** nothing built in; `alive()` is a scope (`query.scope(alive)`), so a missed call is a leak: wave 4 and 8 tests must cover deleted rows.
10. **SQL style:** Laravel generates lowercase SQL; `sql_style` only scans our source, so it's unaffected. Its tokenizer also flags SQL keywords in test strings (`.expect("create")`).

## Decisions (2026-12-03)
Follow Laravel's conventions rather than working around them; these two lift ground rule 3 ("no schema changes"):
1. **Uuids are stored as text on SQLite** (hyphenated, as Laravel binds and reads them); Postgres keeps its native `UUID`. A migration converts every 16-byte BLOB uuid column on SQLite (STRICT tables are rebuilt). Then models use uuids directly: public uuid ids get `Newtype`, and there's no raw-SQL allowlist for uuid lookups. This replaces finding 1's options (a)/(b). Everything that binds a uuid in raw SQL (`domain` sqlx impls, `crates/identity`, `server::session_store`, remaining store SQL) binds text on SQLite.
2. **`created_at` and `updated_at` are Laravel-managed timestamps**, filled by Laravel on create/update, instead of unix seconds the store passes in. A migration converts the columns (and their values) to the timestamp type Laravel's schema builder uses on each driver. Domain types keep `domain::time::Timestamp`; the conversion happens in `From`/`TryFrom`. Other time columns (`expires_at`, `last_seen_at`, ...) stay unix seconds.
3. Consequence: the upgrade is one-way. v0.2.0 can't read the new schema; rollback is restoring the backup taken before migrating (`intf backup` on SQLite; a dump on Postgres). The CHANGELOG says so.
