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

Not modelled at all (not table groups of a wave): `sessions` (Laravel's session payload, read
and written by `server::session_store` and `server::sessions`), and `crates/identity`'s tables.
