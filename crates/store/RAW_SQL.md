# Raw SQL that stays

Store queries that stay raw `sqlx` after the move to Laravel models, and why. Everything else
in a converted table group runs on its models (`src/models/`).

| Method | Module | Why it stays raw |
|---|---|---|
| `AlertStore::claim_deliveries` | `alerts.rs` | One `UPDATE … WHERE id IN (SELECT … LIMIT n FOR UPDATE SKIP LOCKED) RETURNING …` claims and returns the due deliveries. Laravel 0.1.2's builder has no row locks (`FOR UPDATE SKIP LOCKED`) and no update-returning, so a model version would be a select then an update (two statements) and two senders on Postgres could claim the same row. |
