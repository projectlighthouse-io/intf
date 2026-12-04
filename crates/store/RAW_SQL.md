# Raw SQL allowlist

SQL written by hand that stays after a table group moved onto Laravel models
(docs/models-plan.md, step 3), each with why: a model version wouldn't be correct, or Laravel
can't express the statement. Statement counts and timing are not reasons. Where the SQL stays,
it runs through `db::query!` on Laravel's connection unless the row says raw `sqlx`.

| Where | Query | Why it stays SQL |
| --- | --- | --- |
| `server::users::UserStore::create_if` | `INSERT INTO users … SELECT … WHERE $open OR NOT EXISTS (SELECT 1 FROM users) RETURNING …` | Sign-up's "open, or no account yet" rule must be one atomic statement, so two people racing for the first account can't both get one. A model needs an `exists` read and a `create!` (2 statements, plus a write-locked transaction to stay race-free: 4 on Postgres), against 1. |
| `server::social::UserStore::create_social_if` | the same, for a passwordless account with a verified email | Same rule and reason as `create_if`. |
| `store::AlertStore::claim_deliveries` | `UPDATE … WHERE id IN (SELECT … LIMIT n FOR UPDATE SKIP LOCKED) RETURNING …` | Claims and returns due deliveries in one statement. Laravel 0.1.2 has no row locks or update-returning; a model version is select-then-update (2 statements) and two senders on Postgres could claim the same row. |
| `store::JoinTokenStore::use_join_token` | `UPDATE join_tokens SET use_count = use_count + 1 WHERE … RETURNING *` (through `db::query!`, not sqlx) | Check and spend in one statement so two agents can't both take the last use, and return the spent token. A model mass update returns only a row count; a read after it adds a statement and reopens the race. |
| `store::MaintenanceStore::end_expired_maintenance` | `UPDATE machines … RETURNING id, pool_id` (through `db::query!`, not sqlx) | Ends every expired window and says which machines it ended, atomically: a model mass update returns only a count, and reading the expired machines first would let a window that's changed in between be ended without being reported (or reported without being ended). |
| `store::MetricsStore::roll_up` | `INSERT INTO metric_rollups … SELECT … GROUP BY … ON CONFLICT DO UPDATE` (through `db::query!`, not sqlx) | Laravel can't express it: the builder's `insert_using` has no conflict clause, and `upsert` takes values, not a query. Aggregating in Rust and upserting the result would be a read and a separate write, with samples recorded between them missed. |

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
