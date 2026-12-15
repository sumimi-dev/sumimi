//! **The uptime's fact table — what its columns cost, measured on the real
//! rows.**
//!
//! The question: the shape of `uptime_check` has all its columns open (the
//! uptime has to be able to do what Uptime Kuma does, and a column added
//! later is a column the table has to be altered for). What does each column
//! actually cost on the disk?
//!
//! **The rows are the real ones** — the checks this machine's instance really
//! made (eight targets, every five minutes, a couple of days). Nothing is
//! resampled: the latencies, the failures and the error texts are the ones the
//! checker produced.
//!
//! **The writing is the cold tier's** — parquet v2, ZSTD, sorted by
//! `(target_id, checked_at)`, one file for everything (the shards are one file
//! a day, so the row groups are smaller and the footers are heavier; the
//! per-column numbers below are the column's own bytes, which do not move with
//! the file count).
//!
//! The candidates:
//!
//! | name | the shape |
//! |---|---|
//! | `old` | the eight columns the table had before the rename |
//! | `full` | the fourteen columns it has now |
//! | `no_details` | the same, without the JSON details |
//! | `quantized` | the same, with the latency in sixteen levels (the lever that is **not** taken — the owner left it for later) |
//!
//! It also says **how much of each column is filled** — the empty ones cost
//! almost nothing, and the ones that carry the rows are the ones that cost.
//!
//! ```bash
//! cargo run --release --example uptime_shape -p sumimi-service -- <control.sqlite>
//! ```

use anyhow::Result;
use duckdb::Connection;
use rusqlite::Connection as Sqlite;
use std::fs;
use std::path::Path;

/// **One real check** — the shape the product writes.
#[derive(Clone)]
struct Check {
    target_id: String,
    url: String,
    at: i64,
    ok: bool,
    status: Option<i64>,
    latency_ms: Option<i64>,
    error: Option<String>,
    network_ok: Option<bool>,
}

/// **Read the real checks** — the control plane's shape (the checks of the
/// watched servers, one row per check).
fn real_checks(path: &Path) -> Result<Vec<Check>> {
    let conn = Sqlite::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    // **The address that was asked** — the target's own, or one of its
    // endpoints.
    let mut addresses = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT website_id, url FROM uptime_endpoint")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            addresses.insert(row.get::<_, String>(0)?, row.get::<_, String>(1)?);
        }
    }

    let mut checks = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT website_id, at, ok, status, latency_ms, error, network_ok
         FROM uptime_check ORDER BY website_id, at",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let target: String = row.get(0)?;
        let at: i64 = row.get(1)?;
        checks.push(Check {
            target_id: target.clone(),
            url: addresses
                .get(&target)
                .cloned()
                .unwrap_or_else(|| "https://example.com/".to_string()),
            at,
            ok: row.get::<_, i64>(2)? != 0,
            status: row.get(3)?,
            latency_ms: row.get(4)?,
            error: row.get(5)?,
            network_ok: row.get::<_, Option<i64>>(6)?.map(|v| v != 0),
        });
    }
    Ok(checks)
}

/// **The table the product has** — the columns and the types of the data
/// plane's `uptime_check`.
fn build(rows: &[Check]) -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(
        "CREATE TABLE uptime_check (
            target_id  VARCHAR,
            checked_at TIMESTAMP,
            ok         BOOLEAN,
            status     INTEGER,
            latency_ms BIGINT,
            error      VARCHAR,
            network_ok BOOLEAN,
            url        VARCHAR
        )",
    )?;
    {
        let mut appender = conn.appender("uptime_check")?;
        for row in rows {
            let moment = chrono::DateTime::from_timestamp(row.at, 0)
                .map(|m| m.naive_utc())
                .unwrap_or_default();
            appender.append_row(duckdb::params![
                row.target_id,
                moment,
                row.ok,
                row.status,
                row.latency_ms,
                row.error,
                row.network_ok,
                row.url,
            ])?;
        }
        appender.flush()?;
    }
    Ok(conn)
}

/// **The bytes of each column** — what the writer spent on it.
fn column_bytes(conn: &Connection, path: &Path) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size)
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY 1",
    )?;
    let mut rows = stmt.query([path.to_string_lossy().to_string()])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get(1)?));
    }
    Ok(out)
}

/// **How much of each column is filled** — and how many different values it
/// holds. The rows that say nothing cost almost nothing: a null is a bit in
/// the bitmap, and a column with one value is a dictionary of one.
fn fill_rates(conn: &Connection) -> Result<Vec<(String, f64, i64)>> {
    let columns = [
        "target_id",
        "url",
        "monitor_type",
        "checked_at",
        "ok",
        "http_code",
        "transport_code",
        "biz_code",
        "latency_ms",
        "attempt_no",
        "is_final",
        "error",
        "details",
        "network_ok",
    ];
    let mut out = Vec::new();
    for column in columns {
        let (filled, distinct): (i64, i64) = conn.query_row(
            &format!(
                "SELECT count({column}), count(DISTINCT {column}) FROM shaped"
            ),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let total = conn.query_row("SELECT count(*) FROM shaped", [], |row| row.get::<_, i64>(0))?;
        out.push((column.to_string(), filled as f64 / total as f64, distinct));
    }
    Ok(out)
}

/// **One candidate** — the columns it has, and what it costs.
struct Shape {
    name: &'static str,
    columns: &'static str,
}

const SHAPES: &[Shape] = &[
    Shape {
        name: "old",
        columns: "target_id, checked_at, ok, status, latency_ms, error, network_ok, url",
    },
    Shape {
        name: "full",
        columns: "target_id, url, monitor_type, checked_at, ok, http_code, transport_code, \
                  biz_code, latency_ms, attempt_no, is_final, error, details, network_ok",
    },
    Shape {
        name: "no_details",
        columns: "target_id, url, monitor_type, checked_at, ok, http_code, transport_code, \
                  biz_code, latency_ms, attempt_no, is_final, error, network_ok",
    },
    // **The latency quantized into sixteen levels** — the one big lever that
    // is *not* taken (the owner left it for later).
    Shape {
        name: "quantized",
        columns: "target_id, url, monitor_type, checked_at, ok, http_code, transport_code, \
                  biz_code, latency_q, attempt_no, is_final, error, details, network_ok",
    },
];

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let control = args.next().unwrap_or_else(|| {
        format!(
            "{}/sumimi-xcmd/instance.sqlite",
            std::env::var("HOME").unwrap_or_default()
        )
    });

    let checks = real_checks(Path::new(&control))?;
    if checks.is_empty() {
        anyhow::bail!("there are no real checks in {control}");
    }
    let rows = checks.len() as f64;

    let dir = std::env::temp_dir().join("sumimi-uptime-shape");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;

    let conn = build(&checks)?;
    // **The shape the table has now** — the columns that do not exist in the
    // old rows are filled with what the checker would put in them: the stage
    // read off the error text, the kind of probe, the attempt of the round,
    // and the JSON details.
    conn.execute_batch(
        "CREATE TABLE staged AS
         SELECT *, CASE
            WHEN status IS NOT NULL THEN 0
            WHEN lower(coalesce(error, '')) LIKE '%lookup address%'
              OR lower(coalesce(error, '')) LIKE '%dns%' THEN 1
            WHEN lower(coalesce(error, '')) LIKE '%refused%' THEN 2
            WHEN lower(coalesce(error, '')) LIKE '%timeout%' THEN 4
            WHEN lower(coalesce(error, '')) LIKE '%reset%'
              OR lower(coalesce(error, '')) LIKE '%broken pipe%' THEN 5
            ELSE 9 END AS transport_code,
           CASE
            WHEN status IS NOT NULL THEN 'Ok'
            WHEN lower(coalesce(error, '')) LIKE '%lookup address%'
              OR lower(coalesce(error, '')) LIKE '%dns%' THEN 'HostNotFound'
            WHEN lower(coalesce(error, '')) LIKE '%refused%' THEN 'ConnectionRefused'
            WHEN lower(coalesce(error, '')) LIKE '%timeout%' THEN 'Timeout'
            WHEN lower(coalesce(error, '')) LIKE '%reset%'
              OR lower(coalesce(error, '')) LIKE '%broken pipe%' THEN 'ConnectionReset'
            ELSE 'Other' END AS error_kind
         FROM uptime_check",
    )?;
    conn.execute_batch(
        "CREATE TABLE shaped AS
         SELECT target_id, url, 'http' AS monitor_type, checked_at, ok,
                status, status AS http_code,
                transport_code, NULL::INTEGER AS biz_code, latency_ms,
                0 AS attempt_no, true AS is_final, error,
                CASE WHEN status IS NOT NULL THEN NULL
                     ELSE json_object('transport_code', transport_code,
                                      'error_kind', error_kind)::VARCHAR END AS details,
                network_ok
         FROM staged",
    )?;

    // **The latency in sixteen levels** — the quantised copy of the column.
    conn.execute_batch(
        "CREATE TABLE quantized AS
         SELECT *, least(15, CAST(latency_ms * 16 / greatest(1, max(latency_ms) OVER ()) AS INTEGER))
                        AS latency_q
         FROM shaped",
    )?;

    let mut totals: Vec<(String, u64, f64)> = Vec::new();
    for shape in SHAPES {
        let out = dir.join(format!("{}.parquet", shape.name));
        let _ = fs::remove_file(&out);
        conn.execute_batch(&format!(
            "COPY (SELECT {columns} FROM {source} ORDER BY target_id, checked_at)
             TO '{path}' (FORMAT PARQUET, COMPRESSION ZSTD, PARQUET_VERSION 'v2')",
            columns = shape.columns,
            source = if shape.name == "quantized" { "quantized" } else { "shaped" },
            path = out.to_string_lossy().replace('\'', "''")
        ))?;
        let bytes = fs::metadata(&out)?.len();
        totals.push((shape.name.to_string(), bytes, bytes as f64 / rows));

        println!("\n· {}", shape.name);
        for (column, size) in column_bytes(&conn, &out)? {
            println!(
                "    {:<14} {:>7} B  {:>6.3} B/row",
                column,
                size,
                size as f64 / rows
            );
        }
        println!(
            "    {:<14} {:>7} B  {:>6.3} B/row   (the file: {} B)",
            "— the total —",
            bytes,
            bytes as f64 / rows,
            bytes
        );
    }

    // **How much of each column is empty** — the rows that say nothing are
    // the ones that cost almost nothing (a null is a bit in the bitmap).
    println!("\n— how much of each column is empty —");
    for (column, filled, distinct) in fill_rates(&conn)? {
        println!(
            "    {:<14} {:>6.1}% filled   {:>4} different values",
            column,
            filled * 100.0,
            distinct
        );
    }

    println!("\n— the totals —");
    let base = totals
        .iter()
        .find(|(name, _, _)| name == "old")
        .map(|(_, bytes, _)| *bytes as f64)
        .unwrap_or_default();
    for (name, bytes, per_row) in &totals {
        println!(
            "  {:<12} {:>7} B  {:>6.3} B/row   {:>+6.1}%",
            name,
            bytes,
            per_row,
            (*bytes as f64 - base) / base * 100.0
        );
    }
    Ok(())
}
