//! The Parquet probe, with the phases timed separately.
//!
//! Same work as `parquet_probe`, but each step is timed on its own — so a
//! difference between two builds can be pinned on a phase instead of guessed at.

use duckdb::Connection;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join("sumimi-parquet-probe-timed.duckdb");
    let out = std::env::temp_dir().join("sumimi-parquet-probe-timed.parquet");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);

    let t0 = Instant::now();
    let conn = Connection::open(&path)?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb {version}");
    println!("open      {:>8.2} ms", t0.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    conn.execute_batch("CREATE TABLE probe (id BIGINT, name VARCHAR, amount DOUBLE)")?;
    conn.execute_batch(
        "INSERT INTO probe SELECT i, 'row-' || i, i / 7.0 FROM range(100000) t(i)",
    )?;
    println!("insert    {:>8.2} ms", t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM probe ORDER BY id) TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD)",
        out.to_string_lossy().replace('\'', "''")
    ))?;
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!("copy      {:>8.2} ms   wrote {size} B", t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    let back: i64 = conn.query_row(
        "SELECT count(*) FROM read_parquet(?)",
        [out.to_string_lossy().to_string()],
        |row| row.get(0),
    )?;
    println!("read      {:>8.2} ms   {back} rows", t.elapsed().as_secs_f64() * 1000.0);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
    Ok(())
}
