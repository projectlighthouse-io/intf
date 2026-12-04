# Raw SQL that stays

The store's queries run on Laravel models (see docs/models-plan.md). These stay raw `sqlx`
queries, each for the reason given. Statement counts are from `QUERY_COUNTS.md`.

| Method | Query | Why raw |
| --- | --- | --- |
| `MaintenanceStore::end_expired_maintenance` | `UPDATE machines … RETURNING id, pool_id` | One statement that ends the windows and says which machines it ended. Laravel's builder has no `RETURNING`; reading first is a second statement (1 → 2). |
| `PingStore::finish_ping` | `UPDATE ping_runs … RETURNING …` | One statement that records only the first answer (`replies IS NULL`) and returns the run. No `RETURNING`; reading after is a second statement, and a race between them. |
| `MetricsStore::roll_up` | `INSERT INTO metric_rollups … SELECT … GROUP BY … ON CONFLICT DO UPDATE` | One statement over every sample in the window, in the database. The builder's `insert_using` has no conflict clause, and reading the samples into Rust to upsert them would move 10k rows per call. |
