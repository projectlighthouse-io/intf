# Models plan

Branch `models/laravel` from `master` @ `d69cb2f` (v0.2.0, the Laravel for Rust migration merged). Merge into `master` when every gate is green.

Goal: every table intf owns is a `#[model]` (Laravel for Rust 0.1.2). Raw `sqlx::query*` is gone from `store` and `server` except on a short, written allowlist. 192 raw query call sites at the start.

## Status at the start (what the migration already did)
- Laravel reads our database settings and owns the one pool (`database::laravel_connection` / `database::pool`); `store::SqlStore` runs on that pool.
- Every task, command, request and WebSocket runs inside a Laravel context (`laravel::task::spawn`; a lint test keeps `tokio::spawn` out of `server`). This was the old step 0.5.
- Auth is Laravel's session guard over our `users` table (`server::guard`); sessions are Laravel's, stored in our own `sessions` table by the `intf` driver (`server::session_store`), so `sessions` is ours but not modelled (its format is Laravel's session payload). (Since moved onto Laravel's own `database` driver and table: see "Sessions on Laravel's table".)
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
42 tables in `migrations/`. All but `sessions` (Laravel's payload, our driver) and the unused `organizations`, `organization_members`, `team_invitations` are modelled; identity's seven since wave 3 (identity), below.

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

## Step 1.5: done (branch `models-conventions`)
- **Migration `20261203000001_laravel_uuids_and_timestamps`.** SQLite: 30 tables rebuilt (new table, copy, drop, rename, indexes; columns, order, checks, keys, partial indexes, STRICT/WITHOUT ROWID and `AUTOINCREMENT` counters kept). Every uuid column (`uuid`, `sessions.public_id`, `passkeys.public_id`, `passkeys.user_handle`) becomes `TEXT … CHECK (LENGTH(..) = 36)`, converted from the BLOB with `HEX`. Every `created_at`/`updated_at` becomes `TEXT` in Laravel's format (from unix seconds, or from `CURRENT_TIMESTAMP` text on the toolkit's `users`, `api_tokens`, `social_accounts`, whose defaults now write Laravel's format). Postgres: the 26 `created_at`/`updated_at` columns become `TIMESTAMP(6) WITHOUT TIME ZONE` (`TO_TIMESTAMP(x) AT TIME ZONE 'UTC'`, or `x AT TIME ZONE 'UTC'` from `TIMESTAMPTZ`, default `NOW() AT TIME ZONE 'UTC'`); uuids unchanged. Down: the same rebuild back (`UNHEX`, `UNIXEPOCH`; `EXTRACT(EPOCH …)` on Postgres), checked to give back the exact schema and rows.
- **Code.** `domain::ids`: per-driver sqlx impls for the public ids (text on SQLite, `UUID` on Postgres) plus `laravel::Newtype`; `StoredUuid` for bare uuids in raw SQL (teams, passkeys, trusted devices, sessions, API tokens; replaces the toolkit's `db::Uuid<T>`). `domain::time::Stamp`: a `Timestamp` as a Laravel-managed column; domain `FromRow` structs read those fields `#[sqlx(try_from = "Stamp")]`, raw SQL binds `Stamp(now)`. `Timestamp` ↔ `laravel::time::Timestamp` conversions for models. `unanswered_pings` does its arithmetic on `UNIXEPOCH(created_at)` / `EXTRACT(EPOCH FROM created_at)`.
- **Tests.** `tests/upgrade.rs` fills a database at `20261130000030` the way v0.2.0 wrote rows (every table with a uuid or a managed time), migrates, and reads everything back through the store. Store tests changed only where they asserted the stored form: `columns.rs` (the uuid pin flipped; the `instance_settings` model uses Laravel's `updated_at`), `activity.rs` (`the_table_rejects_inconsistent_actors` binds a text uuid and a timestamp so only the actor CHECK can fail), and the harness/`query_counts` seeding binds `UserUuid`/`TeamUuid`. Query counts unchanged.

## Waves 1 and 2: done (branch `models-waves-1-2`)
- **Wave 1** (`models: api tokens`). `ApiTokenRow` (`server::models`); `UserStore::api_tokens`, `create_api_token`, `revoke_api_token` run on it. `known_devices` was already a model (step 1); no raw SQL left on it. `instance_settings` stays unmodelled (finding 1).
- **Wave 2** (`models: users and sign-in records`). `UserRow`, `PasswordResetRow` (key `user_id`), `EmailVerificationRow`, `SocialAccountRow`, each with `From` into the app types (`User`, `ApiToken`). Every `UserStore` method in `users.rs` and `social.rs` and the `users` write in `sessions.rs` run on them; verification links are written and completed in a Laravel transaction, as the raw code did in a sqlx one. A reset token replaces the old one with one upsert on `user_id` instead of delete + insert in a transaction. Raw SQL left: `create_if` and `create_social_if` (`crates/store/RAW_SQL.md`), the `sessions` table (Laravel's payload) and `store`'s `display_name` read (finding 15). The guard (`server::guard::Users`, `AuthUser`), argon2 → bcrypt rehash, reset, verify, GitHub/Google, 2FA and passkey sign-in are unchanged in behaviour: same checks in the same order, same constant-time comparisons.
- **Statements** (`crates/server/tests/user_query_counts.rs`, v0.2.0 → now, SQLite / Postgres): `reset_link_token` 4 → 3 / 5 → 3; every other method the same (`verification_token` 3 / 4, `verify_email` 6 / 7, `find_or_create_social` 2–4, the rest 1–2).
- **Tests.** Sign-in binaries (`accounts`, `api_tokens`, `mail`, `passkeys`, `sessions`, `social`, `teams`, `two_factor`, `web_foundation`, `user_query_counts`) green on Postgres. On SQLite all green except three that fail only from finding 14's stall (TOTP codes made for the previous 30 s window age out while requests stall: `two_factor::trusted_browser_skips_the_challenge`, `trusted_browsers_are_listed_and_can_be_forgotten`, `passkeys::ceremonies::no_passkeys_means_no_passkey_second_factor`), plus `agents::maintenance_silences_alerts_and_actions_need_the_name` (presence timing). That last one passes on the base commit (bisected to wave 2's first model queries in requests). On Postgres, `agents` has three failures (`hub_then_spoke_join_and_come_online`, `quiet_machines_go_offline_and_stuck_joins_fail`, `maintenance_silences_…`) in join/activity paths that don't touch these tables; not checked against the base on Postgres. The coordinator's file-backed multi-connection SQLite harness is the fix for the stall.

## Waves 7, 9, 11: done (branch `models-waves-7-9-11`)
- **Models** (`store/src/models/`): `activity.rs` (`ActivityEvent`, `Notification`), `access.rs` (`AccessRule`, `FirewallState`), `rollouts.rs` (`AgentRollout`, key stand-in `version`; filter by both key columns). `TryFrom` into `domain::activity::ActivityEvent` and `domain::access::AccessRule` (actor, activity, selectors, labels and ip are checked there); `From` for `Notification`, `FirewallState`, `RolloutStep`.
- **Methods moved:** every `ActivityStore` method, `NotificationStore` (moved out of `alerts.rs` into its own `notifications.rs`), every `AccessStore` method but `update_access_rule`, every `RolloutStore` method. Store tests unchanged.
- **Raw SQL left:** `update_access_rule` (`crates/store/RAW_SQL.md`): `UPDATE … RETURNING` is one statement; a model update returns no row, so it would be two.
- **Query counts:** `notify` 3/5 → 1/1 and `start_rollout` 4/6 → 1/1 (SQLite/Postgres): one multi-row `db::table(..).insert` / `insert_or_ignore` instead of a transaction with one insert per user or machine (one statement is atomic, so no transaction or write lock). Everything else unchanged.
- Findings:
    - **Server tests call the store outside the application.** `crates/server/tests` are `#[tokio::test]` and call `t.app.store.…` directly, so the first model query there panics (`db::manager()` / `laravel::now()` outside the application). Not seen before because `remember_device` is only reached through requests. Fix, in `store/src/lib.rs`: `SqlStore::new` keeps `Context::current()` (the server and the store tests build it inside the application), and `SqlStore::in_app(work)` runs `work` in the caller's context, or that one if there's none. Every model-backed method body is `self.in_app(async move { … }).await`. **Every wave needs this**; the merge should keep one copy. It agrees with wave 8's per-call `t.laravel.scope(..)` in tests (inside a context, `in_app` does nothing), and needs no test changes.
    - **Multi-row inserts are one statement.** `db::table(M::META.table).insert(Vec<db::Values>)` (and `insert_or_ignore`) sends one `INSERT … VALUES (..), (..)`. An empty list sends nothing. The loops listed under Harness can use it where the rows don't need reading back.
    - **`insert_or_ignore` and CHECKs (finding 7) in practice.** `agent_rollouts.version` has a length CHECK, which SQLite's `INSERT OR IGNORE` would skip silently; `start_rollout` checks it in Rust first and fails as the table would (a `Db` error).
    - **No `UPDATE … RETURNING` on models.** A mass update returns a count; `update()` on a model needs it loaded. `db::query!(..).update_returning()` exists (raw SQL on Laravel's connection) if the allowlist wants Laravel there instead of sqlx.
    - **Other groups' tables in filters.** Without their models, joins became subqueries on `db::table`: `pool_activity` (`team_id = (SELECT team_id FROM pools …)`), `firewall_states` and `rollout_steps` (`machine_id IN (SELECT id FROM machines …)`), `set_access_mode` (`db::table("pools")`, with `deleted_at IS NULL` written out). Same rows and order. After wave 4/5 merge: `Pool`/`Machine` columns there, and `alive()` for `set_access_mode`.
    - **Destructuring a model needs `..`** (it has a hidden `__connection` field).
    - **`Label` and `IpAddress` aren't `Newtype`**: the models keep them as `String` and parse in `TryFrom` (a bad value is `Corrupt`, as sqlx's decode was).
    - **Parallel builds:** a second copy of the workspace built into the same `target/` overwrites this one's artifacts (path crates hash the same) and leaves stale binaries that look fresh. Don't share a target dir between checkouts.

## Findings (Laravel for Rust 0.1.2)
1. **`instance_settings` has no code.** No store method or query reads or writes it, so there was nothing to switch. The worked example is `known_devices` instead (wave 1, one store method with a test). Model `instance_settings` when something uses it (`tests/columns.rs` already maps it: `#[key] key: String`, `db::Json` value).
2. **Public uuids can't be model columns on SQLite.** *(Solved by step 1.5: uuids are text on SQLite now, the public ids are `Newtype`, and `uuid_newtypes_find_and_read_stored_uuids` replaces the pin. The original finding follows.)* Laravel binds a `Uuid` as text on SQLite and reads it from text; our SQLite `uuid` columns are 16-byte BLOBs (STRICT). A filter by uuid silently matches nothing and reading one fails (`uuid_newtypes_miss_blob_uuids_on_sqlite` pins it); Postgres (native `UUID`) works. So the public ids did **not** get `Newtype`. Options for wave 2+: (a) keep uuid lookups/reads in raw SQL on the allowlist (models for everything else, selected without the `uuid` column); (b) a hand-written `Value`/`Decode` for the public ids that picks `Binary` on SQLite and `Uuid` on Postgres from the current default connection's driver (works, but relies on the conversion happening inside a context with one connection); (c) a schema change to text uuids on SQLite (breaks ground rule 3). Recommend (a) now, (b) as an experiment in wave 4.
3. **Internal ids can't be model keys.** `ModelKey` needs `Serialize + Display`; our ids are deliberately not `Serialize`. Keys stay `id: i64`; typed id fields elsewhere need `#[serde(skip)]` (a model derives `Serialize`).
4. **Composite keys:** a model has exactly one `#[key]`. `known_devices` (and later `machine_labels`, `alert_rule_channels`, ...) use one column as a stand-in key; never find/update/delete those by key.
5. **Timestamps:** a field named `created_at`/`updated_at` is stamped with Laravel's clock on create/update/upsert. *(Since step 1.5 those columns are Laravel's: keep the names, type them `laravel::time::Timestamp`; see `models/mod.rs`.)*
6. **Transactions:** Laravel begins deferred transactions (no `BEGIN IMMEDIATE`, no advisory lock). `models::write_lock` adds the Postgres advisory lock; on SQLite a read-then-write transaction must write first (or use `transaction_with_attempts`, which retries SQLite busy/snapshot errors). Every Laravel query inside the callback joins the transaction; raw sqlx queries don't, and on in-memory SQLite (one connection) mixing them hangs.
7. **Upserts:** model `upsert` needs at least one update column (no `DO NOTHING`) and gives conflicting rows a new `updated_at` if the model has that field. `insert_or_ignore` exists only on `db::table(..)`, and on SQLite it is `INSERT OR IGNORE`, which also skips rows that fail a CHECK or NOT NULL (Postgres's `ON CONFLICT DO NOTHING` only skips unique conflicts). Use it only where nothing but the unique key can fail. Check `db::excluded` upserts (presence) on both drivers in wave 5.
8. **`create!` reads the row back** (`RETURNING *`): with a `db::Json` float in a tagged enum the insert succeeds and the create then fails (`json_floats_in_tagged_enums_dont_read_back`).
9. **Soft deletes:** nothing built in; `alive()` is a scope (`query.scope(alive)`), so a missed call is a leak: wave 4 and 8 tests must cover deleted rows.
10. **SQL style:** Laravel generates lowercase SQL; `sql_style` only scans our source, so it's unaffected. Its tokenizer also flags SQL keywords in test strings (`.expect("create")`).
11. **Laravel's timestamp format, per driver** (step 1.5, read from `laravel-rust-database` 0.1.2). The schema builder's `timestamp`/`timestamps()` is `timestamp(6) without time zone` on Postgres and `datetime` on SQLite, with the connection's `time_precision` (default 6, microseconds). On SQLite Laravel writes text itself, `2026-12-03T10:00:00.123456+00:00` (UTC, `T`, 0/3/6/9 fraction digits, `+00:00`), and reads that, `CURRENT_TIMESTAMP`'s `2026-12-03 10:00:00`, `Z`/`±hh:mm` offsets, integers (unix seconds) and Julian-day reals. It round-trips, and the text sorts as time even with mixed fraction lengths (`+` sorts before digits). Two deviations, both forced:
    - **SQLite STRICT tables can't declare `datetime`** (only `INTEGER`, `REAL`, `TEXT`, `BLOB`, `ANY`), so the columns are `TEXT` holding exactly Laravel's text. Laravel decodes by value, not declared type, so this is invisible to it.
    - **Postgres session time zone.** Laravel binds a model's timestamp as `timestamptz` into the `timestamp` column, which Postgres converts in the *session's* zone, and reads it back assuming UTC: on a server not in UTC, model times would shift. `server::database` (and the store test harness) now connect with the `timezone=UTC` startup parameter (no extra statement). Our own raw SQL binds a plain `timestamp` (`domain::time::Stamp`), which doesn't depend on the zone, and the migration converts with `AT TIME ZONE 'UTC'`.
    - Precision: models stamp microseconds; the store's raw SQL writes whole seconds (`now` is a unix-second `Timestamp`), and reads floor to seconds. Both are the same type and format, so they compare and sort together (pinned by `laravel_timestamps_and_raw_sql_agree`).
12. **SQLite rebuilds need foreign keys off.** Dropping a parent table (`users`, `pools`, `machines`, ...) with `foreign_keys = ON` fails on our `ON DELETE RESTRICT` children (even with `defer_foreign_keys`, the commit fails), and the pragma does nothing inside a transaction. So the SQLite migration is `-- no-transaction` and runs `PRAGMA foreign_keys = OFF; BEGIN; …; COMMIT; PRAGMA foreign_keys = ON;` itself. If a statement fails, sqlx reports the error and the transaction is never committed (intf stops on a failed migration; SQLite drops an uncommitted transaction), so nothing is half-applied, and the migration isn't recorded, so it runs again next start. `AUTOINCREMENT` counters (`sqlite_sequence`) are carried over so deleted ids aren't reused.
13. **The toolkit can't read the new schema.** The compatibility tests that wrote with the toolkit crates now write on the schema it knew (`run_to(20261130000030)`), migrate, and read with `identity` (`reads_what_factor2_wrote`, `toolkit_passkeys_sign_in_here`, `reads_what_the_toolkit_wrote`). The two checks that the toolkit reads what intf wrote now run after undoing the migration (the down path), which is the only way older code can read it.
14. **Laravel parks connections, which starves raw sqlx on the same pool (blocker for mixing).** After each of its own queries, Laravel keeps the connection checked out of the sqlx pool, "parked" for its next query, for up to `PARK_IDLE` = 1 s (`laravel-rust-database` `db/pools.rs`; always on for configured connections, no setting). Raw sqlx on `store::Pool` (the same pool, `native_pool()`) can't use a parked connection: it waits in sqlx until the sweeper returns it. With one connection (the server tests' in-memory SQLite) every model → raw switch stalls 1–2 s (measured: raw `SELECT 1` after `users.any()` took 1.8 s; on the base commit 0.3 ms). After wave 2 every signed-in request does one (the guard's `find` is a model, the session save is raw), so the server suite slows from seconds to minutes and the timing-sensitive `agents::maintenance_silences_alerts_and_actions_need_the_name` fails (presence moves on while requests stall). It was latent before: `known_devices` (`remember_device`) at sign-in. In production (10 connections) parked connections only shrink what raw queries can get, for up to a second. Fixes, in order of preference: (a) raw code takes connections through Laravel (`db::connection_for::<DB>(name).acquire()` leases the parked connection; `store::run!` would bind `&mut *conn` instead of `&Pool`), which touches every raw call site; (b) the server/store test harnesses give in-memory SQLite more than one connection (a shared-cache named memory database), which changes locking (table locks, `SQLITE_LOCKED`); (c) finish the waves so little raw SQL remains in a request (`sessions` stays raw: its writes happen on every request). Until one lands, models mixed with raw SQL in one request are slow on 1-connection SQLite.
15. **Where the sign-in models live: `server`.** `users`, `api_tokens`, `password_resets`, `email_verifications` and `social_accounts` have no `domain::store` trait; their code was always `server`'s (`UserStore`, the guard behind Laravel's auth, the account pages). Moving them into `store` would mean a new trait and moving `User`, `ApiToken`, the reset/verify rules and their errors with them, for no reader outside `server`. So the models are `pub(crate)` in `server::models` (same conventions as `store::models`), and `store`'s own `users` read (`TeamStore::display_name`, `COALESCE(name, email)`) stays raw for wave 3+ to decide.
16. **`UserStore` needs an application context.** Model calls panic outside one; every request, command and task has one, but `tests/social.rs` called `UserStore` straight from `#[tokio::test]`. Its two tests now wrap their bodies in `t.laravel.scope(async || { … })`, as step 0 did for the store tests: a harness change, assertions untouched.
17. **`laravel::Error` isn't a `std::error::Error`.** thiserror's `#[from]` (which makes it the `source`) doesn't compile on it, so `VerifyError::Other`, `ResetError`, `SocialError::Db`, `UnlinkError::Db` hold it with hand-written `From`s. Methods on models return `laravel::Result`; the handlers already mapped every error through `server_error` (any `Display`). `create_if` stays `sqlx::Error`: registration's "email taken" check reads the `DatabaseError`'s unique violation, which a model error would only give back through `downcast_ref`.
18. **`CITEXT` compares as text against a bound string.** Postgres's `users.email` is `CITEXT`, but a model filter binds a `TEXT` parameter, so `email.eq(x)` resolves to `text = text`, case-sensitive. Lookups keep `LOWER(email) = LOWER(x)`, as `db::raw!` inside the model query.
19. **Model builders have no `select`, and a `#[has_many]` registers a route scope.** A relation adds an inventory entry used by route-model binding, which nothing here needs; `by_social` filters `users.id IN (SELECT user_id FROM social_accounts WHERE …)` with `db::table(..).select([..])` as the subquery (one statement, as the join was).
20. **Counting on Postgres needs a warm pool.** The first query on each of the pool's five connections logs statements of its own, so per-call counts varied run to run. `tests/user_query_counts.rs` runs every method once to warm the pool, then counts a second pass; the numbers are stable.

## Wave 8 (alerts, branch `models-wave-8`)
- Models in `store/src/models/alerts.rs`: `AlertChannelRow` (`SoftDeletes`; `config` an opaque `Vec<u8>`), `AlertRuleRow`, `AlertRuleChannelRow` (pivot, `alert_rule_id` stand-in key), `AlertStateRow` (`alert_rule_id` stand-in key), `AlertDeliveryRow`. Every `AlertStore` method runs on them except `claim_deliveries` (raw, `store/RAW_SQL.md`). `NotificationStore` (same file) is wave 7's and stays raw here.
- Statement counts: `alert_rules` 13 → 3 (the 11 per-kind inserts are one multi-row `insert_or_ignore`), `save_alert_rule` 5/7 → 3/5 (channels replaced by one delete and one multi-row insert). The rest unchanged.
- **No `#[belongs_to_many]` for rules ↔ channels.** `sync` reads the linked keys before it writes, so it costs more statements than delete + one insert, and isn't a transaction by itself; eager-loading channels would read whole channel rows (sealed config included) to get ids. The pivot model does both in fewer statements; the sync stays in one `db::transaction`.
- **No row locks or update-returning in the builder.** `FOR UPDATE SKIP LOCKED` and `UPDATE … RETURNING` aren't expressible, so the delivery claim stays raw (a model version would be two statements and could double-claim on Postgres).
- **`None` in a mass-update setter doesn't infer** (`FillValue` has two impls for `Option<_>`): write `None::<T>`.
- **`insert_or_ignore` has no conflict target.** `open_alert` was `ON CONFLICT (alert_rule_id, machine_id) WHERE closed_at IS NULL DO NOTHING`; now any unique conflict is ignored, so reopening in the same second an alert opened (a primary-key clash) returns `false` instead of an error. On SQLite `INSERT OR IGNORE` would also skip CHECK failures; `alert_states` has none, and `alert_rules`' defaults pass its checks.
- **Server tests that call the store directly need a Laravel scope.** `#[tokio::test]` bodies that call a converted method (or `evaluate::tick`, `watch::tick`, `deliver::pass`) outside a request panic (`db::manager()` outside the application). Wrapped in `t.laravel.scope(..)`, as `mail.rs` already did: `alerts.rs` (`offline_alert_opens_once_sends_signed_and_closes`, whole body), `agents.rs` (the `watch::tick`/`evaluate::tick` calls), `reencrypt.rs` (`create_alert_channel`). No call or assertion changed. Every later wave hits this; one harness answer (e.g. a scoped `TestApp` helper) would be better than per-call wraps.
- **Laravel parks its connections; raw sqlx then waits (blocker for the SQLite server tests, not fixed here).** After a framework query, Laravel keeps the connection checked out from the sqlx pool for 1–2 s (`PARK_IDLE` in `laravel-rust-database/src/db/pools.rs`, no setting to turn it off for configured pools; only Laravel's refresh-database test mode skips it). Raw `sqlx` on the same pool (`native_pool`) can't use a parked connection, so on the server test app's single in-memory SQLite connection every raw query after a model query stalls ~2 s. `evaluate::tick` mixes them (raw `machines`, `firewall_states` after model `alert_rules`, `open_alerts`): one tick takes ~4 s, and in `agents.rs` `maintenance_silences_alerts_and_actions_need_the_name` the stopped pi agent's last heartbeat lands in that window, so pi is Online again and the asserted alert never fires. It fails on SQLite and wasn't changed (a behaviour test). Production pools have more connections, so it's latency there, not a stall, but every mixed raw/model path pays it once the pool is busy. Options for the coordinator: give the server test harness a multi-connection SQLite (a temp file, like the store's `file_app`), or run raw store SQL on Laravel's connection (`db::query!`) so it shares parked connections, until every wave is converted.

### Findings from waves 5, 6, 10
24. **A model's `upsert` takes at most six update columns** (`Columns` is implemented for typed tuples up to six, or an array of one type). `save_facts` has ten: it upserts through `db::table(..).upsert(values, ["machine_id"], [names])` instead. There, `unique_by` must be a name: a typed column (`MachineFacts::machine_id`) is written qualified (`on conflict ("machine_facts"."machine_id")`), which SQLite accepts and Postgres rejects as a syntax error.
25. **No `UPDATE … RETURNING`.** Mass updates return a row count. Two methods that update and report in one statement stay raw (`crates/store/RAW_SQL.md`); `mark_stale_offline` writes first, reads, then updates (3 statements however many machines).
26. **Store calls outside a context.** Server tests call `app.store` directly, and an upgraded WebSocket (`ws.on_upgrade`) may run outside the request's context; Laravel's database calls panic there. `SqlStore` keeps the context it was made in (`Context::current()` in `SqlStore::new`, which runs inside the application) and runs model work through `SqlStore::in_app`, which uses the caller's context when there is one and the store's otherwise. No test changed for it.
27. **Refusals inside a transaction.** A `db::transaction` callback returns `laravel::Result`; a store refusal (`PoolFull`, `Taken`) is returned as `laravel::Error::from(StoreError)` so the transaction rolls back (a failed statement aborts a Postgres transaction anyway), and `models::machines::store_error` downcasts it back.
28. **Read-then-write on SQLite.** `add_machine` must read the pool's taken addresses before it inserts. Laravel's deferred transaction would read a stale snapshot and fail with `SQLITE_BUSY_SNAPSHOT` under concurrent joins (`concurrent_joins_get_distinct_addresses`), so on SQLite it first runs a write that changes nothing (`UPDATE machines SET id = id WHERE id = 0`), which takes the write lock, waiting its turn like `BEGIN IMMEDIATE` did.

## Decisions (2026-12-03)
Follow Laravel's conventions rather than working around them; these two lift ground rule 3 ("no schema changes"):
1. **Uuids are stored as text on SQLite** (hyphenated, as Laravel binds and reads them); Postgres keeps its native `UUID`. A migration converts every 16-byte BLOB uuid column on SQLite (STRICT tables are rebuilt). Then models use uuids directly: public uuid ids get `Newtype`, and there's no raw-SQL allowlist for uuid lookups. This replaces finding 1's options (a)/(b). Everything that binds a uuid in raw SQL (`domain` sqlx impls, `crates/identity`, `server::session_store`, remaining store SQL) binds text on SQLite.
2. **`created_at` and `updated_at` are Laravel-managed timestamps**, filled by Laravel on create/update, instead of unix seconds the store passes in. A migration converts the columns (and their values) to the timestamp type Laravel's schema builder uses on each driver. Domain types keep `domain::time::Timestamp`; the conversion happens in `From`/`TryFrom`. Other time columns (`expires_at`, `last_seen_at`, ...) stay unix seconds.
3. Consequence: the upgrade is one-way. v0.2.0 can't read the new schema; rollback is restoring the backup taken before migrating (`intf backup` on SQLite; a dump on Postgres). The CHANGELOG says so.

## Wave 4: done (branch `models-wave-4`)
- **Models.** `models/pools.rs`: `PoolRow` (`route_key = "uuid"`, `SoftDeletes`, so `alive()` is live now). `models/join.rs`: `JoinTokenRow`, `JoinAttemptRow` (both `route_key = "uuid"`). Named `…Row` so they don't clash with the domain types. `TryFrom<PoolRow> for Pool` and `TryFrom<JoinAttemptRow> for JoinAttempt` check `Slug`, `Cidr`, `Port`, `Secs`, `IpAddress` on the way out (a bad value is `StoreError::Corrupt`); `From<JoinTokenRow> for JoinToken`. Those value types aren't `Newtype` (they validate), so the models hold `String`/`i32`/`i64`/`Vec<u8>` and convert, rather than deriving more on `domain`. `db::Json` is `sqlx::types::Json`, so the domain's `Json<Vec<_>>` fields move across unchanged.
- **Methods.** All 26 of `PoolStore`, `JoinTokenStore`, `JoinAttemptStore` run on Laravel; no `sqlx::query` left in `pools.rs` or `join.rs`. `create_pool` and `delete_pool` are `db::transaction_with_attempts(3, ..)` with `write_lock` (they read before writing, so on SQLite a lost race retries from the start instead of failing). `pools` (summary with machine counts) and `token_machines` are model queries with joins, `group_by` and aggregate selects. `set_hub` checks the machine with `db::exists`; `revoke_join_token` keeps the first revoke time with `update_values` + `db::raw!("COALESCE(..)")`; `update_attempt` sets `machine_id` only when given (was `COALESCE`); `stalled_attempts` filters the last step with a per-driver `db::raw!` JSON expression.
- **Kept as SQL:** `use_join_token`'s spend, as `db::query!` (Laravel's connection, not raw sqlx): a mass update can't return the row, and check-and-spend must stay one statement. Listed in `crates/store/RAW_SQL.md`.
- **Tenant/soft-delete scoping.** Every pool lookup goes through `alive()`; `pool(team, uuid)` also filters `team_id`; tokens found by hash only in live pools (`live_tokens()`), `revoke_join_token` filters `pool_id`. Existing tests already cover another team's uuid (`another_teams_pool_is_not_found`, `revoke_is_scoped_to_the_pool`) and deleted rows (`find_pool_ignores_deleted`, `a_deleted_pool_frees_its_slice_and_slug`, `deleted_pool_token_is_invalid`); no test changed.
- **Query counts:** unchanged on both drivers (`create_pool` 3/5, `delete_pool` 2/4, the rest 1/1).
- **Findings.**
  21. A model's mass update (`Model::query()..update()`) has a setter per field (`.name(v)`), not `.set(Model::name, v)` (that's only on the inner builder). `create()` needs every non-`Option` field unless it's `#[default]` (columns with a database default: `wg_port`, `use_count`, ...).
  22. Unique violations come through `laravel::Error` as a downcastable `sqlx::Error`, so `models::unique` maps them to `StoreError::Taken` like `crate::unique` does for raw SQL. A failed insert inside `db::transaction` is returned as the callback's error (rollback) and mapped after, never swallowed inside (a Postgres transaction is unusable after a failed statement).
  23. No `UPDATE … RETURNING` on models; `db::query!(..).update_returning_as::<Row>()` does it with the model as the row type.

## Wave 5: done (branch `models-waves-5-6-10`)
- **Models** (`models/machines.rs`): `Machine` (route key `uuid`), `MachinePresence` (key `machine_id`, `BelongsTo<Machine>`), `MachineFacts` (key `machine_id`), `MachineLabel` (`label` stands in for the `(machine_id, label)` key). Columns holding `domain::types` text types (`MachineName`, `IpAddress`, `WgPublicKey`, `Endpoint`, `AgentVersion`, `Label`) are `String` and parsed in `TryFrom` (a bad value is `Corrupt`, as their sqlx `Decode` made it); integer keys and foreign keys between our own tables are `i64` so joins compare like with like; other ids are the `Newtype` ids.
- **Methods**: every `MachineStore` method and `set_maintenance` run on them. `machines` is still one query: `machines` joined with `machine_presence`, read into `WithPresence(Machine, MachinePresence)` (a hand-written `db::FromRow` that reads both models from the row). Labels stay their own call (`labels`), one query. `record_presence` (the heartbeat) is one `UPDATE`. Lists of labels are one multi-row insert (deduplicated in Rust, replacing `ON CONFLICT DO NOTHING`), so `add_machine`/`edit_machine` no longer grow per label; `mark_stale_offline` is three statements whatever the number of machines (stamp `offline_since`, read the going machines, mark them offline), instead of one per machine.
- **Raw left** (`crates/store/RAW_SQL.md`): `end_expired_maintenance` (`UPDATE … RETURNING`).
- **Query counts** (SQLite / Postgres): `add_machine` 6/8 → 6/7, `edit_machine` 5/7 → 3/5, `mark_stale_offline` 5/7 → 3/5; the rest unchanged.
- **Hot path** (`record_presence`, 10k calls, SQLite WAL file, interleaved with the base build on a loaded machine): base 1546–4440 ms, models 1431–2480 ms; no slower within the noise.
- **Tests**: store green on SQLite and Postgres. `cargo test -p server --test agents` on Postgres: green but the two known flaky tests; on SQLite (one in-memory connection at the time) the agents tests stalled on Laravel parking its connection, the harness issue fixed on `models/laravel`.

## Wave 6: done
- **Models** (`models/mesh.rs`): `AgentConnection` (`BelongsTo<Machine>`), `MeshLink` (two `BelongsTo<Machine>`, `machine_a`/`machine_b` by foreign key), `PingRun` (`replies` is `db::Json<Vec<Option<f64>>>`), `TerminalSession`.
- **Methods**: every `AgentConnectionStore`, `MeshLinkStore` and `TerminalStore` method; `start_ping`, `unanswered_pings` (its seconds arithmetic is a per-driver `db::raw!` filter), `latest_ping`. `upsert_link` is a model upsert on `(machine_a_id, machine_b_id)` (Laravel adds `updated_at = excluded.updated_at`); `set_latency` keeps `updated_at` as it was (`update_values` would stamp it); `is_connected` is `exists()`.
- **Raw left**: `finish_ping` (`UPDATE … RETURNING`).
- **Query counts**: unchanged (all 1). Once, on Postgres, `MetricsStore::rollups` (still raw) counted 2: the counter is process-wide and caught a stray statement; reruns give 1.
- **`SqlStore::in_app` boxes the work**: with every method wrapped, the query-count test (one `async fn` awaiting every method) overflowed its stack; boxing keeps each call's future off the caller's.

## Wave 10: done (not yet measured)
- **Models**: `models/metrics.rs` `MachineMetric`, `MetricRollup` (composite keys; `machine_id` stands in, since a key must be `Display` and `domain::time::Timestamp` isn't); `models/logs.rs` `LogSource`, `LogLine` (`BelongsTo<LogSource>`; never reads Postgres's `message_tsv`).
- **Methods**: `record_metric` is a model upsert whose conflict sets `machine_id = excluded.machine_id`, keeping the first sample as `ON CONFLICT DO NOTHING` did (a model upsert needs an update column; `insert_or_ignore` would also swallow CHECK failures on SQLite, finding 7). `metrics`, `rollups`, `prune_metrics`, `prune_rollups` are model queries and deletes. Logs: `append_logs` is one multi-row insert plus the source update (was one insert per line), `delete_log_source` one transaction of two deletes, `logs` a model query with optional filters (`filter(Option<Condition>)`) and the search as a per-driver `db::raw!` (FTS5 `MATCH` on SQLite, `@@ PLAINTO_TSQUERY` on Postgres), `prune_logs` a delete with a subquery.
- **Raw left**: `roll_up` (`INSERT … SELECT … ON CONFLICT DO UPDATE`).
- **To measure in the final pass** (per the coordinator, no tests or benches were run for this wave): query counts of `append_logs` (expected down: 4/6 → 2/4) and every other wave-10 method (expected unchanged); hot paths `record_metric` (now a Laravel upsert: most at risk of the 10% gate), `append_logs` (multi-row insert: expected faster), `record_presence` (wave 5), `roll_up` (raw, unchanged). If `record_metric` is more than 10% slower it goes back to raw `INSERT … ON CONFLICT DO NOTHING` and on this list.

## Step 4: test results (2026-12-04, `models/laravel` after every wave)
What each check is for, and what it found.

| Check | Why | Result |
|---|---|---|
| `cargo test -p store -p server`, SQLite | Behaviour unchanged after moving the queries onto models | 334/334 after one fix (below) |
| The same on Postgres | Both databases are supported, and SQL differs between them | 334/334 after one fix (below) |
| Query counts (`QUERY_COUNTS.md`, `user_query_counts.rs`) | No method sends more statements than before (no N+1) | None went up; `append_logs` down, 4/6 → 2/4 |
| Raw SQL allowlist (`sql_style.rs`) | Raw `sqlx::query` only where `RAW_SQL.md` says why | Passes |
| Hot paths (`INTF_BENCH=1 … hot_paths`) | Agent writes (presence, metrics, logs) must not get >10% slower | Within noise or faster; table below |
| `deno task test`, `deno task build`, `make types` | Pages and their generated types unchanged | Pass, no diff |
| Upgrade: v0.2.0 binary, then this branch on the same database | Existing installs keep their users, sessions and data | Pending |

Fixes the test pass needed (test harness only; no behaviour test changed):
- `user_query_counts` counted a fresh connection's setup as a statement: it now opens every connection before counting.
- On Postgres, sqlx looks up an unknown column type (`CITEXT`, `tsvector`) once per connection with its own `pg_type` query; the counters charged it to whichever method came first (`create_if`, `update_access_rule`, `logs` +1). Both counters now skip it.

Hot paths, base `dd48e8b` (before the waves) vs this branch, same machine, medians:

| Path | SQLite | Postgres |
|---|---|---|
| presence upsert, 10k | 854 → 822 ms | 9.8 → 11.3 s (runs vary 8–14 s on both; within noise) |
| metric insert, 10k | 1204 → 1125 ms | 9.3–16.1 → 9.4–9.7 s |
| minute rollup | 15 → 15 ms | 9–18 → 10–12 ms |
| log append, 100 × 100 | 490 → 170 ms | 1.45 → 0.6 s |

## Framework pass (branch `models-framework`)
Correctness and Laravel's conventions over statement counts: the last raw `sqlx` writes in `store` and `server`'s users moved onto Laravel.
- `update_access_rule`, `finish_ping`: model mass update, then `find`, in one `db::transaction` (write first, so the row stays locked until the read). 1/1 → 2/3.
- `end_expired_maintenance`, `roll_up`: same single statement through `db::query!` (`update_returning_all_as`, `insert`). Counts unchanged.
- `create_if`, `create_social_if`: `users::first_account_rule`, a `db::transaction_with_attempts` taking `store::write_lock` (now public), then `exists` and `create!`. `create_if` 1/1 → 2/4, a new social account 4/4 → 5/7.
- `claim_deliveries`: correction to wave 8's finding: the builder has `lock_for_update()` / `skip_locked()` (left out on SQLite). Now a write-locked `db::transaction_with_attempts` selecting the due rows `FOR UPDATE SKIP LOCKED`, then one mass update (`attempts = attempts + 1`). 1/1 → 2/4.
- Left: `models::machines::lock_machines` (the SQLite no-op `UPDATE` in `add_machine`) isn't `write_lock`'s equivalent: `write_lock` does nothing on SQLite, while `lock_machines` takes SQLite's write lock up front.

## Sessions on Laravel's table (branch `laravel-sessions`)
Our own session driver (`intf`, `server::session_store`: raw sqlx over a `sessions` table of our shape) is gone. Sessions use Laravel 0.1.2's `database` driver (`SESSION_DRIVER=database`, set in `web::SessionSettings::apply` with table `sessions`, the default connection, unencrypted) and its table, exactly as `laravel::session::table!()` makes it: `id` string primary key, `user_id` big integer nullable indexed, `ip_address` string(45) nullable, `user_agent` text nullable, `payload` long text, `last_activity` timestamp indexed (Laravel's SQLite text / `timestamp(6)` UTC on Postgres). Migration `20261204000100` (both dialects, with down) rebuilds the table in that shape.

What Laravel's driver does itself: every request reads the row (`last_activity` within the lifetime) and writes it back with the user id, IP, user agent and `last_activity = now`; a new session id (sign-in, password change) destroys the old row and writes a new one; Laravel's `update_password` deletes the user's other rows (`destroy_others`); the 2-in-100 lottery deletes expired rows. Remember-me is unchanged: Laravel's guard and `remember_web` cookie over `users.remember_token`, independent of the table.

What intf adds on top, through the `server::models::SessionRow` model (no raw SQL):
- **Browser list** (`sessions::list`): the user's rows with `last_activity` within the lifetime, newest first: user agent, IP, last seen.
- **Stable list ids.** Laravel's table has no id that's safe to show (`id` is the cookie's secret), and its driver can't be given a column of ours without forking it. So the id lives in the session itself: `sessions::PublicId` (web group, after `StartSession` and the legacy sign-in) puts a UUIDv7 at `_public_id` in any session that has none, and the list reads it from `payload`. Laravel keeps a session's attributes when it gives the session a new id, so the id survives sign-in, as the old `public_id` column did; it's new after a sign-out (`invalidate` clears the session). This is why sessions stay unencrypted (`SESSION_ENCRYPT` would hide the payload).
- **End one** (`sessions::end`): finds the user's row whose payload has that public id, deletes it, clears the remember token. **End others** (`sessions::end_others`, password change and the "sign out everywhere else" button): deletes the user's rows except the current session id (`Session::id`), clears the remember token. Laravel's own `destroy_others` is reachable only through `Auth::update_password` (the `SessionInternals` trait isn't exported), so this is the same delete done through the model.
- **`session:prune`**: deletes rows idle longer than the lifetime (Laravel's `collect_garbage` rule), through the model; Laravel has no such command and its store isn't reachable from outside the middleware.
- **Legacy sign-in** (`legacy_sign_in`, toolkit cookies from before v0.2.0): reads the toolkit row by id from Laravel's table (its JSON now in `payload`, live if `last_activity` is within the lifetime), signs the user in, carries `_public_id` over and deletes the row.

Upgrade: nobody is signed out. The migration converts each live row: `payload` = `data` as text with the row's `public_id` put in as `_public_id`; `last_activity` = `last_seen_at` (the last write, so a session expires when it did before; rows without one count back from `expires_at` by the default 14-day lifetime); `ip` → `ip_address`. Expired rows and rows that aren't a (UTF-8) JSON object are dropped; nothing could read them. The down migration converts back (`expires_at` = `last_activity` + 14 days).

Gaps against Laravel 0.1.2, recorded rather than forked: no public, stable per-row id (worked around with the payload key above); `destroy_others` and the session store aren't callable by applications, so ending sessions and pruning go through the model on the same table and rules.

## Keys and locks (branch `models-keys`)
Two workarounds removed: models that named one column of a composite key as their key, and a SQLite-only lock in `add_machine`.

**Keys.** A model has one `#[key]`, and Laravel uses it for `find`, `save`, `delete`/update of a loaded model, route binding, and (`model/update.rs`, `single_table`) for any mass update or delete whose query has a subquery filter, a join, an order or a limit: those run as `WHERE <key> IN (SELECT <key> …)`. With a stand-in key such a write reaches every row sharing that one column's value. Migration `20261204000200_surrogate_keys` (SQLite: a `-- no-transaction` rebuild with foreign keys off, as finding 12; Postgres: `ALTER TABLE`; both with down files) gives each table a surrogate `id` primary key and keeps the old key as a UNIQUE constraint on the same columns, so unique rules, error messages and upsert conflict targets (`record_metric`, `roll_up`, `open_alert`'s open-alert index) are unchanged. Rows are kept; on SQLite ids follow the old key order. WITHOUT ROWID tables become rowid tables.

| Model | Was keyed by | Now | Unique |
|---|---|---|---|
| `KnownDevice` | `device` | `id` | `(user_id, device)` |
| `MachineLabel` | `label` | `id` | `(machine_id, label)` |
| `AlertStateRow` | `alert_rule_id` | `id` | `(alert_rule_id, machine_id, opened_at)`; open-alert partial index kept |
| `AgentRollout` | `version` | `id` | `(version, machine_id)` |
| `MachineMetric` | `machine_id` | `id` | `(machine_id, recorded_at)` |
| `MetricRollup` | `machine_id` | `id` | `(machine_id, size, bucket_at)` |
| `AlertRuleChannelRow` | `alert_rule_id` | removed: a pivot | PK `(alert_rule_id, alert_channel_id)` unchanged |

- `alert_rule_channels` is a pivot, and Laravel 0.1.2's pivot form (`#[belongs_to_many]` with an optional `#[join_row]`, which "has no key") has no model of its own. So no id and no model: it is `models::ALERT_RULE_CHANNELS`, read and written as a set through `db::table` (wave 8's delete + insert, not `sync`, which needs the rule loaded and reads first).
- Audit of every use: no live wrong-row write was found. Every update/delete on these models filtered by plain columns (no subquery, join, order or limit), so `single_table` passed them through unchanged, and nothing called `find`/`save`/`delete` on a loaded one. The hazard was latent (e.g. `AlertStateRow` closed through a pool subquery would have closed every state of those rules).
- One read had to change: `labels` joined `machines`, and a model query with a join selects `*`, so `machines.id` would have been read as the label's new `id`. It filters `machine_id IN (SELECT id FROM machines …)` instead (same rows and order, one statement).
- `tests/upgrade.rs` fills the old tables on the v0.2.0 schema, migrates, and checks every row has a distinct id, reads back through the store, new rows get new ids, and the old keys still refuse duplicates.
- Hot path to watch: `machine_metrics` is now a rowid table plus a unique index (one more B-tree write per sample on SQLite). `record_metric` must stay within the 10% gate.

**Locks.** `models::write_lock(postgres)` is now one lock on both drivers, taken as a write transaction's first statement: Postgres `PG_ADVISORY_XACT_LOCK(1)`; SQLite `UPDATE instance_settings SET key = key WHERE key = ''`, a write that changes nothing but takes the database's write lock (what `BEGIN IMMEDIATE` takes). Laravel 0.1.2 can't begin `IMMEDIATE` (`TransactionManager::begin(conn, None)`; no begin-mode option anywhere in its transaction API). `models::machines::lock_machines` is gone: `add_machine` takes `write_lock` like everyone else. Every `write_lock` user (`add_machine`, `remove_machine`, `edit_machine`, `mark_stale_offline`, `create_pool`, `delete_pool`, `remember_device`, `delete_alert_channel`, `save_alert_rule`, `claim_deliveries`, `delivery_sent`, `delivery_failed`, `delete_log_source`, `append_logs`, and `server`'s `first_account_rule`) is now serialized on SQLite too, instead of relying on write-first ordering or `SQLITE_BUSY` retries. The `transaction_with_attempts` callers keep their retries for a lock wait past the busy timeout.
- Statement counts (SQLite, +1 each, the lock): the 13 store methods above other than `add_machine` (unchanged, it already had `lock_machines`), `create_if` 2 → 3, a new social account 5 → 6. Postgres unchanged.

Post-merge test pass: `cargo test -p store` and `-p server` on SQLite and Postgres (especially `upgrade`, `query_counts`, `user_query_counts`, `concurrent_joins_get_distinct_addresses`, alerts, machines, mesh, rollouts, activity), and `INTF_BENCH=1 … hot_paths` for `record_metric`.

## Wave 3 (identity, branch `models-identity`)
The identity crate's tables and `store::teams` moved onto models; no raw `sqlx` is left in `crates/identity/src` or `crates/store/src/teams.rs` (their `RAW_SQL` entries are gone). No schema change: the tables already had Laravel's uuids and `created_at` from step 1.5, and the toolkit-era byte formats (sealed secrets, SHA-256 hashes, credential ids as opaque `Vec<u8>`; the credential as webauthn-rs' serde JSON in `db::Json`) are unchanged.
- **Models.** `store/src/models/teams.rs`: `TeamRow` (`mesh_range` `#[default]`), `team_members` as a pivot, no model (`TEAM_MEMBERS` through `db::table`, rows read as `TeamMember`: its key is `(team_id, user_id)`, and a model's one key would be a stand-in, as "Keys and locks" removed elsewhere), `TeamUserRow` (the `users` columns teams need: `id`, `name`, `email`, `current_team_id`; sign-in stays `server`'s `UserRow`), and `memberships()` + `MemberOf` (`teams` joined with `team_members`, read as the team model plus the pivot row, like wave 5's `WithPresence`). These are **public** (`store::TeamRow`, ...), the one exception to "models are private to `store`": `identity` depends on `store` (not the reverse), and both read these tables. `identity/src/models.rs` (private): `TotpSecretRow` (key `user_id`), `BackupCodeRow`, `TrustedDeviceRow`, `PasskeyRow`.
- **API.** The team functions, `TwoFactor::new` and `Passkeys::new` no longer take a `store::Pool`: models run on Laravel's default connection, so a pool argument would be ignored. Callers in `server` (handlers, `current_team`, `access`, `alerts`, `pages`, `state`) dropped it. `identity::Error::Database` and `PasskeyError::Database` hold a `laravel::Error` (hand-written `From`, finding 17); a passkey's duplicate credential is `db::is_unique_violation`.
- **Atomicity, rule by rule.**
  - TOTP replay: one model mass update `SET last_used_step = step WHERE user_id = ? AND confirmed_at IS NOT NULL AND (last_used_step IS NULL OR last_used_step < step)`; accepted only if it changed a row. Concurrent uses of one code: Postgres re-checks the filter on the locked row after the first commits, SQLite has one writer; only one changes the row.
  - Confirm: the same conditional update (`confirmed_at IS NULL`), now in one `db::transaction` with the backup codes it issues (both or neither; before, a failure between them left two-factor on without codes).
  - Backup codes single-use: mass update `SET used_at WHERE user_id AND code_hash AND used_at IS NULL`, accepted on one row changed.
  - Trusted browsers: mass update `SET last_used_at WHERE token_hash AND user_id AND expires_at > now`; revoke is a delete filtered by `user_id` and `uuid`.
  - Regenerating codes vs. turning two-factor off: both are `db::transaction_with_attempts(3, ..)` taking `store::write_lock` (driver from the transaction, `tx.driver()`); regenerate checks `confirmed_at IS NOT NULL` inside and refuses with a rolled-back error, so codes are never written for a user whose two-factor was just turned off (before: check, then a separate transaction). Codes are replaced with one delete and one multi-row insert.
  - Setup: delete the user's *unconfirmed* secret and insert, in one transaction; a confirmed secret is never deleted by a racing setup (the insert fails on the key instead).
  - Teams: a team and its owner's membership are created in one transaction; role checks are one read by team and user (`role`, `membership`, `membership_by_uuid`), as before. `current` clears a stale pick as before (not a security check: access is re-read on every request).
  - Passkey sign count (`used`): one update by id, as before (not compare-and-set; webauthn-rs' counter check is advisory).
- **`store::TeamStore`.** `mesh_range` (`first_or_fail`, `Cidr` parsed on the way out, `Corrupt` if bad), `current_team`, `display_name` (`name` else `email`, as `COALESCE`) on the models, through `SqlStore::in_app`; `ping` is `db::query!("SELECT 1")` on Laravel's connection. `store`'s raw-error helper `db` had no caller left and is gone.
- **Tests (harness only, no assertion changed).** The identity tests ran on bare sqlx pools; models need an application. `identity/tests/common` builds one per test (`#[laravel::test(app = common::app)]`), like `store/tests/common`: SQLite in a temp WAL file with four connections (one in-memory connection would stall on Laravel parking it, finding 14, since the tests' helpers insert rows with raw SQL), or a fresh Postgres database when `TEST_DATABASE_URL` is set. So each test now runs on one database per run (SQLite by default, Postgres with the variable) instead of SQLite always plus Postgres; the loops became straight code and the calls lost the pool argument. The toolkit `teams` tests use `common::sqlite_app` (that crate is SQLite only). `server/tests/web_foundation.rs` dropped the pool from its test route's identity calls.
- **To run after the merge** (none were run here): `cargo test -p identity` on SQLite and with `TEST_DATABASE_URL` (all three files, including `reads_what_factor2_wrote`, `toolkit_passkeys_sign_in_here`, `reads_what_the_toolkit_wrote`, `the_toolkit_reads_what_we_wrote_after_a_rollback`); `cargo test -p store --test sql_style --test query_counts` (`TeamStore` counts: `mesh_range`, `current_team`, `display_name`, `ping` should stay 1) and `--test upgrade`; `cargo test -p server --test teams --test two_factor --test passkeys --test web_foundation --test accounts --test sessions --test agents --test alerts --test reencrypt` on both databases.

## Rate limits on Laravel (branch `laravel-throttle`)
The toolkit `throttle` crate is gone from `server` and the workspace. `server::rate_limit` keeps `[rate_limits]` (same shape, same features, same `by` keys) and maps it onto Laravel 0.1.2's `laravel::rate_limit` (`attempt`, `check`, `hit`, `clear`, `Limit::per`), which counts in the default cache store. Laravel's `Throttle` route middleware isn't used: our limits are per feature (one budget across several routes), keyed by parts the handler knows (email from the form, machine, user), and login-style flows count only failures.
- **Store.** Laravel's default cache store is `memory` (`CACHE_STORE` would change it, and our Laravel env never sets it): counts are per instance and reset on restart, as before; each application (each test) has its own. Several instances would set the store to the database or Redis (both compare-and-swap, which the limiter needs); no code change.
- **Algorithm: sliding window → token bucket (GCRA).** Laravel's limiter isn't a fixed window either: a key starts with `max` attempts and gets one back every `span / max`. The old `SlidingWindow` was an estimate (previous fixed window weighted by overlap): it allowed the first `max` at once, a steady rate close to `max` per `per`, and up to `2 * max - 1` within one `per` across a window boundary.
  - **Login and two-factor** (`Feature::guards_a_guessable_secret`; the login limit also covers password confirmation and passkeys): `Limit::per(max, max * per)`. The same first `max` attempts, then one back each `per`. Never more than `max` within any `per` (stricter than before: no boundary doubling) and a steady rate of one per `per` (stricter than about `max` per `per`). So brute-force protection is at least as strict over every time span; the cost is that a person who used all `max` tries gets them back one per `per` instead of all at once. Default `login` 5/minute: 5 tries, then one a minute.
  - **Every other feature** (`register`, `password_reset`, `join`, `agent_connect`, `ping`, `terminal_open`, `api`, `alert_test`): `Limit::per(max, per)`, as configured. Same steady rate (`max` per `per`) and the same worst case within one `per` (`2 * max - 1`) as the old window; `Retry-After` is now the wait for the next single attempt (`per / max`), not for the window to drain. None of these guards a guessable secret (join tokens are 256 random bits; the rest are signed in, or cost emails, which also have their own per-link rules).
- **Keys unchanged.** Feature keys `feature:part=value|…` (email case-folded), and the flows' own keys `login:{email}|{ip}`, `two-factor:{user}|{ip}`, `confirm:{user}|{ip}`, `passkeys:login|{ip}`, `passkeys:second-factor:{user}|{ip}`. Laravel stores each under `rate_limit:` + a SHA-256 prefix of the key. The old limiters each had their own store; now all share one namespace, which is safe because the prefixes differ and `login`/`two_factor` are only counted through the flows' own keys.
- **Responses unchanged.** Over a feature limit: `AppError::TooManyRequests` (429, `Retry-After` in whole seconds rounded up), or under a form field "Too many attempts. Try again in N seconds." where a handler uses `handlers::limited`. Flows: check before the work (refused: the same Inertia validation error on `email`, `code`/`backup_code`, `passkey`, `password`/`current_password`), hit on failure, clear on success, as before. The flows now share `handlers::limited` for the message instead of building it four times. A store failure is still a logged 500.
- **Config.** `config.rs` unchanged. `rate_limit::check` also refuses `max` above `u32::MAX` (Laravel counts in `u32`); the shipped limits are far below.
- **API.** `RateLimiter::hit` as before; `RateLimiter::standalone` (a throttle limiter) became `RateLimiter::failures` → `rate_limit::Failures` (`check`/`hit`/`clear` returning `AppError`); `state::Limiter` is gone and `App::login_limiter`/`two_factor_limiter` are `Failures`. The `rate_limit::contract` module (a conformance check for pluggable throttle stores) is gone: there's no store of ours to plug in any more.
- **Tests.** No behaviour test changed. In `rate_limit.rs`: `memory_store_passes_the_contract` (ran the contract on throttle's `MemoryStore`) became `counts_on_laravels_cache`, the same assertions on a bare Laravel application's cache plus check/hit/clear of `Failures`; new `secret_guarding_limits_never_pass_max_in_one_window` (the mapping) and `check_refuses_a_max_laravel_cant_count`.
- **To run after the merge** (none were run here): `cargo test -p server --lib rate_limit`; `cargo test -p server --test accounts --test sessions --test two_factor --test passkeys --test http --test agents --test alerts --test cli --test web_foundation` (login/2FA/confirm throttles and success clearing them, reset and register limits, 429 + `Retry-After`, the agent sockets, alert test, `config:show`; every page test goes through `App::new`, which now builds `Failures`).

## Config on Laravel (branch `laravel-config`)
The toolkit's `configured` and `db` crates are gone from intf's runtime.
- **Env vars**: read through Laravel's `config::Env::from_process()` (the process, then `.env` in the working directory, Laravel's blank and quote rules). `PORT`, `INTF_ADDR` and `APP_ENV` come from the same `Env`, so `.env` still sets them though it isn't loaded into the process.
- **Files: the gap.** Laravel 0.1.2 builds config from env vars into sections (`#[derive(Section)]`, `#[config::section]` functions); it has no config files to layer and no `env(...)` values. Existing installs have `config/default.toml` and `config/<APP_ENV>.toml` with `env(...)` values, so `server::config::files` reads them the way `configured` did: tables merge key by key, the five `env(...)` forms, every missing required var reported at once, strings parsed where a number or bool is wanted, unknown keys an error (with the key's path), and `config:show` redacting `secret_` values, secret-named keys and URL passwords. It's intf code on the `toml` crate, not the toolkit.
- **Secrets**: `secrecy::SecretString` (what `configured` re-exported), re-exported as `server::config::{SecretString, ExposeSecret}`; Laravel has no secret type.
- **Durations**: `server::config::duration` parses with Laravel's time library (jiff's friendly format, days as 24 hours). Laravel's own sections read whole seconds or minutes from env vars, which would change every existing file.
- **Pool**: Laravel's `ConnectionConfig` holds the pool settings but isn't read from files (it also holds the connection), so `[database.pool]` is `server::config::PoolConfig` with the toolkit's keys and defaults, applied to Laravel's connection in `database::laravel_connection`.
- **Left**: `configured` stays a dependency (no default features: only `secrecy`'s re-exports) for one `use configured::ExposeSecret;` in `server::state`, which the throttle swap owns. Change it to `crate::config::ExposeSecret` and delete the `configured` lines from both `Cargo.toml`s.

## Laravel project layout (branch `laravel-layout`)

The repository root is laid out the way Laravel for Rust 0.1.2 states it (its doc comments and
`make:*` generators): `src/app.rs`, `src/routes/web.rs`, `src/console/mod.rs`,
`database/migrations/<YYYY_MM_DD_HHMMSS>_<name>.rs`, `resources/`,
`config/`, `public/`, `storage/`, `tests/`.

- **The app is the root package.** `crates/server` (package `server`) moved to the root as
  package `intf`, binary `intf`; the root `Cargo.toml` is `[package]` + `[workspace]`. Nothing
  forced the old name. `crates/{agent,domain,identity,proto,store,wg}` stay.
- **Renames in `src/`, only where Laravel names a file:** `framework.rs` → `app.rs`,
  `routes.rs` → `routes/web.rs`, `commands/` → `console/`. The ungrouped routes (health
  checks, installer, agent sockets) moved out of `app.rs` into `routes/edge.rs`. There is no
  `routes/api.rs`: Laravel's `api` routes are `/api`-prefixed in the `api` group, and intf has
  none. Laravel for Rust states no `src/http/` convention, so `handlers/`, `requests/`,
  `middleware.rs` and `web.rs` (the `web` middleware group) keep their names.
- **Paths:** `include_str!`s of `resources/`, `build.rs`'s embedded `public/` and `config/`,
  the test harnesses' `#[path]` to `crates/store/tests/common/stale_databases.rs`, the
  `sql_style` scans (now `src/`, `tests/`, `crates/`), and `make types`/`release`/`test-pg`
  (`-p intf`). ts-rs still writes to `resources/js/types` (`.cargo/config.toml`, relative to
  the root); `make types` gives no diff.

### `.env.example` and Laravel's env names

intf hands Laravel its environment (`config::laravel_env`, `replace_env`): Laravel never reads
the process env itself, so "the env vars Laravel reads" are the ones intf reads and maps. The
framework's names (laravel-rust-core 0.1.2 `config/*.rs`) that mean something for intf are
listed first in `.env.example`, in Laravel's `.env.example` order (app, server, log, database,
session, mail); intf's own follow (`MAIL_URL`, `TRUSTED_PROXY`, backups, `BACKUP_S3_*`,
`GITHUB_*`/`GOOGLE_*`).

- **Already Laravel's:** `APP_NAME`, `APP_ENV`, `APP_KEY`, `APP_URL`, `DATABASE_URL` (Laravel
  for Rust reads `DATABASE_URL`, not `DB_DATABASE`; `DB_CONNECTION` stays unread: the URL's
  scheme picks the driver), `RUST_LOG`, `LOG_FORMAT`.
- **Laravel's name now read, old one kept as fallback** (`Config::apply_laravel_env`; the
  Laravel name wins when both are set): `SERVER_HOST`/`SERVER_PORT` over `INTF_ADDR` (each
  replaces its half; `PORT` still applies when none is set), `MAIL_FROM_ADDRESS`/`MAIL_FROM_NAME`
  over `MAIL_FROM` (name defaults to `APP_NAME`, as in Laravel), `APP_PREVIOUS_KEYS` appended
  to `APP_KEY` (a comma list in `APP_KEY` still works), `LOG_LEVEL` when `RUST_LOG` is unset,
  `LOG_FORMAT=text` as an alias of `pretty`.
- **Newly read, Laravel's meaning:** `SESSION_LIFETIME` (minutes), `SESSION_COOKIE`,
  `SESSION_SAME_SITE`, `SESSION_SECURE_COOKIE` (into `server.secure_cookies`),
  `DB_MAX_CONNECTIONS`.
- **Left out:** `APP_DEBUG` (intf always hands Laravel `false`; its error pages are its own),
  `CACHE_STORE`, `QUEUE_CONNECTION`, `SESSION_DRIVER`, `MAIL_MAILER`, `LOG_CHANNEL`: intf fixes
  these (no queue worker, the `database` session driver, `MAIL_URL` picks the mailer, stdout
  logging), so listing them would suggest a knob that does nothing.
- `config:show` shows the values these set. The log target is `intf` now (was `server`).

### Migrations: one per table, on the schema builder, and a conversion from sqlx

- **Layout.** `database/migrations/*.rs`, compiled with `laravel::db::migrations!` and
  registered with `.with_migrations(..)` (`src/database.rs`, `src/app.rs`); `build.rs` reruns on
  `database/migrations`. Laravel's `migrate:status` and `make:migration` are on;
  `migrate:fresh`, `schema:dump`, `db:seed` and `key:generate` still refuse. No schema dump, no
  baseline SQL (`database/schema/` is gone).
- **One migration per table or tight group, Laravel-named, in foreign-key order:**
  `0001_01_01_000001_create_users_table` (users, password_resets), `000002_create_sessions_table`
  (`laravel::session::table!()`), `000003_create_api_tokens_table`,
  `000004_create_email_verifications_table`, `000005_create_two_factor_tables` (totp_secrets,
  backup_codes, trusted_devices), `000006_create_passkeys_table`,
  `000007_create_social_accounts_table`, `000008_create_known_devices_table`,
  `000009_create_organizations_table` (+ members), `000010_create_teams_table` (+ members,
  invitations), `000011_create_instance_settings_table`, `000012_create_pools_table`,
  `000013_create_machines_table` (+ facts, presence, labels, agent_connections, and the
  `pools.hub_machine_id` foreign key, which needs `machines`), `000014_create_join_tables`,
  `000015_create_mesh_tables` (mesh_links, ping_runs, terminal_sessions),
  `000016_create_activity_tables` (+ notifications), `000017_create_access_rules_table`
  (+ firewall_states), `000018_create_alert_tables`, `000019_create_metric_tables`,
  `000020_create_log_tables`, `000021_create_agent_rollouts_table`. `000000` and `000022`
  convert legacy databases (below) and do nothing on a new one.
- **Builder types.** `id()` (SQLite `integer primary key autoincrement`, Postgres `bigserial`),
  `foreign_id(..).constrained()`/`.references(..)` with `restrict_on_delete()` where the legacy
  key had `ON DELETE RESTRICT`, `uuid` (Postgres `uuid`, SQLite `varchar` holding the
  hyphenated text, as step 1.5 decided), `timestamp` for Laravel's `created_at`/`updated_at`
  (`timestamp(6)` / `datetime`), `big_integer` for unix-second times, `boolean`, `double`,
  `binary`, `jsonb`, `string` (`varchar(255)` on Postgres) for short or length-checked text and
  `text` for the rest, `enumeration` for every text enum (a `varchar` with an
  `IN (...)` check). Column names, nullability, defaults, uniques, indexes and foreign keys are
  the legacy ones; names are Laravel's (`<table>_<cols>_unique|index|foreign`), so the store's
  unique-violation maps name `machines_pool_id_name_unique`, `machines_wg_public_key_unique`,
  `pools_team_id_slug_unique`, `join_tokens_token_hash_unique`. Models needed no change.
- **Checks** are `table.check(name, ..)`: ranges, comparisons and cross-column rules with
  `col(..)` conditions; `LENGTH(..)` and the JSON-shape checks as `db::raw!` conditions (the
  builder's `Expr` has no `length` or JSON-type function), the JSON ones branched on the driver
  (`JSON_VALID`/`JSON_TYPE` vs `JSONB_TYPEOF`). Kept only on SQLite, where the column type
  doesn't already enforce it: booleans `IN (0, 1)`, `JSON_VALID` on JSON text. Dropped: the
  `LENGTH(uuid) = 36` checks on SQLite (the uuid newtypes always write 36 characters; Postgres's
  `uuid` type enforces it), `STRICT` (the builder writes `varchar`/`datetime`/`tinyint(1)`,
  which STRICT tables can't declare; the domain and model types keep values typed) and
  `WITHOUT ROWID` on `instance_settings` (storage only).
- **Raw statements, only where the builder can't:** Postgres `CITEXT` (extension, and
  `users.email`/`email_verifications.email` altered to it; SQLite gets `collation("nocase")`
  from the builder); the four partial unique indexes (`pools (team_id, slug) WHERE deleted_at IS
  NULL`, `machines (pool_id, name)` and `(pool_id, mesh_ip) WHERE removed_at IS NULL`,
  `alert_states (alert_rule_id, machine_id) WHERE closed_at IS NULL`; the same SQL on both
  drivers); log search (SQLite: the FTS5 table and its two triggers; Postgres: the generated
  `message_tsv TSVECTOR` column, whose GIN index is the builder's
  `index("message_tsv").algorithm("gin")`); and the `created_at` defaults of `users`,
  `api_tokens` and `social_accounts` as `db::raw!` expressions (Laravel's text format on
  SQLite, `NOW() AT TIME ZONE 'UTC'` on Postgres), since `use_current()` writes
  `CURRENT_TIMESTAMP`'s format, which doesn't sort with Laravel's.
- **Conversion of existing databases.** `intf migrate` (never prompts) calls
  `store::schema::migrate`: if `_sqlx_migrations` exists, sqlx applies the legacy migrations the
  database is missing (`database/legacy/{sqlite,postgres}`, same checksums). Then Laravel's
  `Migrator` runs the pending migrations, one transaction each:
  `0001_01_01_000000_set_aside_legacy_tables` sees a `users` table (a legacy database, or one
  the old baseline migration built) and moves the 42 tables aside: Postgres `ALTER TABLE ..
  SET SCHEMA intf_legacy` (indexes, constraints, owned sequences move along, so no name
  clashes); SQLite drops their indexes and the FTS table and triggers, then renames each to
  `_legacy_<name>`. The per-table migrations then run exactly as on a new database, so the
  result is the same schema by construction (Postgres column order included, which `ALTER`s
  couldn't give the tables whose `id` was added last). `0001_01_01_000022_copy_legacy_tables`
  copies every row in foreign-key order (`pools.hub_machine_id` after `machines`), carries the
  id counters over (Postgres `SETVAL` from the legacy sequence; SQLite `sqlite_sequence`, so
  deleted ids aren't reused), refills the FTS index through its triggers, drops the legacy
  tables, `_sqlx_migrations` and the old baseline's `migrations` row. The per-table migrations
  are not skipped: they run, on empty names. If the copy fails it rolls back and stays
  pending, so `serve` refuses to start and a rerun of `intf migrate` resumes with the copy.
  One-way: earlier builds can't read the converted database; restore a backup to go back.
- **Startup check.** `serve` counts registered migrations missing from `migrations`
  (`store::schema::pending`); a legacy database is 23 behind until migrated.
- **Checked.** `crates/store/tests/schema.rs` compares a new database with a v0.2.0 one upgraded
  through the conversion (SQLite: `sqlite_master` text and the pragmas; Postgres: columns,
  constraints, indexes, sequences, triggers, extensions). By hand with the release binary on
  scratch databases (SQLite files and Postgres): new, v0.2.0 (30 legacy migrations, rows in
  users, teams, pools, machines, alerts, logs, sessions), fully legacy (33) and old-baseline
  databases all migrate and come out identical to a new one; rows, uuids, times, the pool's
  hub, id counters, case-insensitive email lookups and log search survive; a second
  `intf migrate` runs nothing; `intf serve` starts on each.
