//! intf control plane: config, HTTP routes, commands. `main.rs` only wires them up.

pub mod access;
pub mod activity;
pub mod agents;
pub mod api_tokens;
pub mod backend;
pub mod client_ip;
pub mod commands;
pub mod config;
pub mod database;
pub mod error;
pub mod error_pages;
pub mod handlers;
pub mod mailer;
pub mod mesh;
pub mod middleware;
pub mod rate_limit;
pub mod requests;
pub mod routes;
pub mod secrets;
pub mod serve;
pub mod shared;
pub mod social;
pub mod state;
pub mod telemetry;
pub mod users;
pub mod ws;
