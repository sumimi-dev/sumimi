//! Sumimi service — the analytics core.
//!
//! The crate is split into a library (this file) and a thin binary so the HTTP API
//! can be integration-tested without spawning a process.

#![forbid(unsafe_code)]

pub mod analyst;
pub mod api;
pub mod auth;
pub mod backup;
pub mod channels;
pub mod clickhouse;
pub mod cold;
pub mod config;
pub mod db;
pub mod debug;
pub mod error;
pub mod event_id;
pub mod favicon;
pub mod geo;
pub mod instance;
pub mod limits;
pub mod machine;
pub mod memcheck;
pub mod migrate;
pub mod models;
pub mod otel;
pub mod otel_db;
pub mod pool;
pub mod postgres;
pub mod props;
pub mod query;
pub mod queue;
pub mod reports;
pub mod rss;
pub mod row;
pub mod schema;
pub mod server;
pub mod session;
pub mod session_key;
pub mod settings;
pub mod sqlite;
pub mod status;
pub mod storage;
pub mod static_files;
pub mod testing;
#[cfg(feature = "tls")]
pub mod tls;
pub mod token;
pub mod uptime;
pub mod ua;
pub mod writer;
