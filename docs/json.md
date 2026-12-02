# JSON: no floats inside tagged enums

Laravel for Rust turns on serde_json's `arbitrary_precision` feature for everything it's linked with, which is the whole `intf` binary. With it, serde_json can't read a float inside a type that serde buffers first:

- an enum with `#[serde(tag = "...")]` (internally tagged) or `#[serde(untagged)]`
- a struct with a `#[serde(flatten)]` field

The error looks like `invalid type: map, expected f64`. Integers, strings and plain structs read fine.

## Where it bites

- **JSON from text or bytes**: `serde_json::from_str` / `from_slice`, an `axum::Json` body, and sqlx's `Json<T>` columns all go this way.
- **Agent messages** (`proto::AgentMessage`, heartbeat metrics and ping times) carry floats inside a tagged enum. The server reads them with `server::agents::parse`, which goes through `serde_json::Value` first; that path reads floats correctly.

## The rule

- Don't store a float inside a tagged, untagged or flattened type in a JSON column.
- When you must read one from text, parse to `serde_json::Value` first, then `serde_json::from_value`.

`crates/server/tests/framework.rs` (`floats_in_tagged_enums_dont_read_back_from_a_json_column`) checks that the restriction still holds. When a Laravel release drops `arbitrary_precision`, that test fails: delete it, `agents::parse` and this page.
