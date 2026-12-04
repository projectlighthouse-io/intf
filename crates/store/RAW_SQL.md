# Raw SQL allowlist

Raw `sqlx::query*` that stays after a table group moved onto Laravel models
(docs/models-plan.md, step 3), each with why a model can't do it in as few statements.
Statement counts are per call, SQLite / Postgres (`crates/store/QUERY_COUNTS.md`,
`crates/server/tests/user_query_counts.rs`).

| Where | Query | Why it stays raw |
| --- | --- | --- |
| `server::users::UserStore::create_if` | `INSERT INTO users … SELECT … WHERE $open OR NOT EXISTS (SELECT 1 FROM users) RETURNING …` | Sign-up's "open, or no account yet" rule must be one atomic statement, so two people racing for the first account can't both get one. A model needs an `exists` read and a `create!` (2 statements, plus a write-locked transaction to stay race-free: 4 on Postgres), against 1. |
| `server::social::UserStore::create_social_if` | the same, for a passwordless account with a verified email | Same rule and reason as `create_if`. |
| `store::AlertStore::claim_deliveries` | `UPDATE … WHERE id IN (SELECT … LIMIT n FOR UPDATE SKIP LOCKED) RETURNING …` | Claims and returns due deliveries in one statement. Laravel 0.1.2 has no row locks or update-returning; a model version is select-then-update (2 statements) and two senders on Postgres could claim the same row. |
| `store::JoinTokenStore::use_join_token` | `UPDATE join_tokens SET use_count = use_count + 1 WHERE … RETURNING *` (through `db::query!`, not sqlx) | Check and spend in one statement so two agents can't both take the last use, and return the spent token. A model mass update returns only a row count; a read after it adds a statement and reopens the race. |
| `store::AccessStore::update_access_rule` | `UPDATE access_rules SET … WHERE id = $n RETURNING …` | One statement. A model can't update and return the row: a mass update returns a count, and an instance update needs the model loaded first, so it would take two. |
| `store::MaintenanceStore::end_expired_maintenance` | `UPDATE machines … RETURNING id, pool_id` | One statement that ends the windows and says which machines it ended. Laravel's builder has no `RETURNING`; reading first is a second statement (1 → 2). |
| `store::PingStore::finish_ping` | `UPDATE ping_runs … RETURNING …` | One statement that records only the first answer (`replies IS NULL`) and returns the run. No `RETURNING`; reading after is a second statement, and a race between them. |
| `store::MetricsStore::roll_up` | `INSERT INTO metric_rollups … SELECT … GROUP BY … ON CONFLICT DO UPDATE` | One statement over every sample in the window, in the database. The builder's `insert_using` has no conflict clause, and reading the samples into Rust to upsert them would move 10k rows per call. |

Not modelled at all (not table groups of a wave):
- `sessions`: Laravel's session payload, read and written by `server::session_store`,
  `server::sessions`, `server::legacy_sign_in` and the `sessions:prune` command.
- `crates/identity`'s tables (passkeys, TOTP, backup codes, trusted devices, teams): wave 3 was
  skipped; `store::teams` reads `teams.mesh_range` and two `users` columns the same way.
- Tooling: `server::database` (migration state and SQLite pragmas), `server::backup` (`VACUUM
  INTO`, `PRAGMA integrity_check`), `server::reencrypt` (a one-off rewrite of sealed columns
  across identity and alerts).

`crates/store/tests/sql_style.rs` (`raw_sql_only_where_allowed`) holds the per-file counts and
fails when raw SQL appears anywhere else.
