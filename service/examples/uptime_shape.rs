//! **The uptime's fact table — what its columns cost, measured on the real
//! rows.**
//!
//! The question: the shape of `uptime_check` is about to change (the HTTP code
//! gets its own column), and some of the columns may not need to exist at all.
//! What does each column actually cost on the disk?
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
//! | `current` | the eight columns the product writes today |
//! | `http_code` | the same, with `status` renamed |
//! | `no_ok` | without `ok` — the judgement is derived, not stored |
//! | `no_ok_url` | without `ok` and `url` — the address is in the control plane |
//! | `minimal` | only the four that any rule needs |
//! | `transport` | with a `transport_code` beside the HTTP code |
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

/// **One candidate** — the columns it has, and what it costs.
struct Shape {
    name: &'static str,
    columns: &'static str,
}

const SHAPES: &[Shape] = &[
    Shape {
        name: "current",
        columns: "target_id, checked_at, ok, status, latency_ms, error, network_ok, url",
    },
    Shape {
        name: "http_code",
        columns: "target_id, checked_at, ok, http_code, latency_ms, error, network_ok, url",
    },
    Shape {
        name: "no_ok",
        columns: "target_id, checked_at, http_code, latency_ms, error, network_ok, url",
    },
    Shape {
        name: "no_ok_url",
        columns: "target_id, checked_at, http_code, latency_ms, error, network_ok",
    },
    Shape {
        name: "minimal",
        columns: "target_id, checked_at, http_code, latency_ms",
    },
    Shape {
        name: "transport",
        columns: "target_id, checked_at, http_code, latency_ms, error, network_ok, url, transport_code",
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
    // **The transport code** — a column that does not exist yet, derived from
    // the error text so that its cost can be measured on the real failures.
    conn.execute_batch(
        "CREATE TABLE shaped AS
         SELECT target_id, checked_at, ok, status, status AS http_code,
                latency_ms, error, network_ok, url
         FROM uptime_check",
    )?;
    conn.execute_batch(
        "ALTER TABLE shaped ADD COLUMN transport_code BIGINT;
         UPDATE shaped SET transport_code = CASE
            WHEN http_code IS NOT NULL THEN 0
            WHEN lower(coalesce(error, '')) LIKE '%lookup address%'
              OR lower(coalesce(error, '')) LIKE '%dns%' THEN 1
            WHEN lower(coalesce(error, '')) LIKE '%refused%' THEN 2
            WHEN lower(coalesce(error, '')) LIKE '%timeout%' THEN 4
            WHEN lower(coalesce(error, '')) LIKE '%reset%'
              OR lower(coalesce(error, '')) LIKE '%broken pipe%' THEN 5
            ELSE 9 END",
    )?;

    let mut totals: Vec<(String, u64, f64)> = Vec::new();
    for shape in SHAPES {
        let out = dir.join(format!("{}.parquet", shape.name));
        let _ = fs::remove_file(&out);
        conn.execute_batch(&format!(
            "COPY (SELECT {columns} FROM shaped ORDER BY target_id, checked_at)
             TO '{path}' (FORMAT PARQUET, COMPRESSION ZSTD, PARQUET_VERSION 'v2')",
            columns = shape.columns,
            path = out.to_string_lossy().replace('\'', "''")
        ))?;
        let bytes = fs::metadata(&out)?.len();
        totals.push((shape.name.to_string(), bytes, bytes as f64 / rows));

        println!("\n· {}", shape.name);
        println!("  {}", shape.columns);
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

    println!("\n— the totals —");
    let base = totals
        .iter()
        .find(|(name, _, _)| name == "current")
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
