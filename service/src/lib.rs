//! Sumimi service — the analytics core.
//!
//! The crate is split into a library (this file) and a thin binary so the HTTP API
//! can be integration-tested without spawning a process.

#![forbid(unsafe_code)]

pub mod analyst;
pub mod api;
pub mod auth;
pub mod badge;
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
pub mod fts;
pub mod geo;
pub mod import;
pub mod instance;
pub mod jsonpath;
pub mod limits;
pub mod machine;
pub mod memcheck;
pub mod migrate;
pub mod models;
pub mod otel;
pub mod otel_db;
pub mod otel_filter;
pub mod otel_proto;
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
pub mod status_page;
pub mod storage;
pub mod static_files;
pub mod testing;
#[cfg(feature = "tls")]
pub mod tls;
pub mod token;
pub mod uptime;
pub mod ua;
pub mod writer;

/// Which DuckDB this build links.
///
/// **The prebuilt says which version it was compiled from** ⇒ ⇒ ⇒ the
/// extensions have to match it ⇒ ⇒ ⇒ so the answer is part of the build, not
/// a guess ⇒ ⇒ ⇒.
pub fn duckdb_version() -> String {
    #[cfg(feature = "duckdb-prebuilt")]
    {
        duckdb::version().to_string()
    }
    #[cfg(not(feature = "duckdb-prebuilt"))]
    {
        duckdb::Connection::open_in_memory()
            .and_then(|conn| conn.version())
            .unwrap_or_else(|_| "unknown".to_string())
    }
}
