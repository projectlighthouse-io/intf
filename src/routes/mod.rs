//! Route files, as Laravel for Rust lays them out under `src/routes`. [`web`]: every page and
//! form, in the `web` group. [`edge`]: health checks, the installer and the agent sockets, without
//! a group. intf has no `/api` routes, so no `api.rs`.

pub mod edge;
pub mod web;
