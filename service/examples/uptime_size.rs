//! How big is one uptime check — **in the engine the product ships**.
//!
//! The uptime's checks live in the control plane (SQLite) today. This measures
//! the same rows in three shapes, so the choice is made on numbers:
//!
//! - **the control plane's SQLite** — the rows as they are written;
//! - **DuckDB** — the same rows in the engine that holds the events;
//! - **Parquet** — the same rows in the cold tier's shape.
//!
//! ```bash
//! cargo run --release --example uptime_size -p sumimi-service
//! ```

use duckdb::Connection;

const ROWS: i64 = 525_600; // a year of one-minute checks
const TARGET: &str = "8a463172-f066-4b6b-b97f-5fde5ecd4a1d";
const URL: &str = "https://cn.x-cmd.com/";

fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join("sumimi-uptime-size");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("uptime.duckdb");
    let parquet = dir.join("uptime.parquet");

    let conn = Connection::open(&path)?;
    conn.execute_batch(
        "CREATE TABLE uptime_target_check (
            id          BIGINT,
            target_id   VARCHAR,
            url         VARCHAR,
            created_at  BIGINT,
            ok          BOOLEAN,
            status      SMALLINT,
            latency_ms  BIGINT,
            error       VARCHAR,
            network_ok  BOOLEAN
        )",
    )?;

    let mut stmt = conn.prepare(
        "INSERT INTO uptime_target_check
         SELECT i, ?1, ?2, 1797000000 + i * 60,
                true, 200, 123, NULL, NULL
         FROM range(?3) t(i)",
    )?;
    stmt.execute(duckdb::params![TARGET, URL, ROWS])?;
    drop(stmt);

    // **The COPY statement's path is a literal** — the duckdb crate's
    // parameters are for values, not for a file name.
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM uptime_target_check) TO '{}' (FORMAT PARQUET, COMPRESSION zstd)",
        parquet.display()
    ))?;

    let duck_bytes = std::fs::metadata(&path)?.len();
    let parquet_bytes = std::fs::metadata(&parquet)?.len();

    println!("rows                    {ROWS}");
    println!(
        "duckdb (the events' engine)  {:>12} B   {:>6.1} B/row",
        duck_bytes,
        duck_bytes as f64 / ROWS as f64
    );
    println!(
        "parquet (the cold tier)      {:>12} B   {:>6.1} B/row",
        parquet_bytes,
        parquet_bytes as f64 / ROWS as f64
    );
    println!("the file also holds the schema and the block headers");

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
