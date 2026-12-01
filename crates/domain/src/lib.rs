//! intf's domain: ids, value types, one type per table, and the store traits. No I/O:
//! the `store` crate implements the traits on SQLite.
//!
//! - Internal ids (`MachineId`) are never serialized; public ids (`MachineUuid`) are.
//! - Every closed set of values is an enum; JSON columns are typed, never `Value`.
//! - Times are [`time::Timestamp`], unix seconds.

pub mod access;
pub mod activity;
pub mod alerts;
pub mod ids;
pub mod ipam;
pub mod join;
pub mod logs;
pub mod machines;
pub mod mesh;
pub mod pools;
pub mod rollouts;
pub mod store;
pub mod time;
pub mod types;
