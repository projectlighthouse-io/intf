# Raw SQL that stays

Each query the store still writes as SQL, and why a model or the query builder doesn't do it.

| Method | Query | Why |
|---|---|---|
| `JoinTokenStore::use_join_token` | `UPDATE join_tokens SET use_count = use_count + 1 WHERE … RETURNING *` (`db::query!`) | Check and spend in one statement so two agents can't both take the last use, and return the spent token. A model mass update returns only a row count; a second read would add a statement and reopen the race. |
