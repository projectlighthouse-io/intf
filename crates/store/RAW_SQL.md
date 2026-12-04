# Raw SQL that stays

Store queries kept as raw `sqlx` after their table was modelled, and why. See docs/models-plan.md, step 3.

| Method | Table | Why |
|---|---|---|
| `AccessStore::update_access_rule` | `access_rules` | `UPDATE … RETURNING` is one statement. A model update can't return the row (a mass update returns a count; an instance update needs the model loaded first), so it would take two. |
