//! **The uptime's cold tier — the shards' shape, measured on the real rows.**
//!
//! The question: when the uptime's checks leave the hot tier and become
//! shards, what do the shards have to look like? Three things are in it:
//!
//! - **the layout** — one file a day for every target, or one file a day for
//!   each target;
//! - **the row group** — DuckDB's default (122 880 rows) or one target's day;
//! - **the format** — parquet v1 (the product's today) or v2 (which opens the//!   delta encodings).
//!
//! **The data is the real one**: the checks this machine's instance really
//! made — eight targets, every five minutes, for a couple of days. Nothing is
//! resampled: the values (the latency, the failures, the errors) are the ones
//! the checker produced.
//!
//! **Why the shape matters**: DuckDB decides the encoding per column and per
//! row group, and the dictionary comes first — a delta encoding is used only
//! when the dictionary overflows, and the dictionary holds `rows / 5` values.
//! So the number of rows and the number of distinct values decide whether the
//! moment column is worth a delta at all.
//!
//! ```bash
//! cargo run --release --example uptime_cold -p sumimi-service -- <control.sqlite> [day]
//! ```

use anyhow::Result;
use duckdb::Connection;
use rusqlite::Connection as Sqlite;
use sumimi::service::storage::Storage;
use std::fs;
use std::path::Path;
use std::time::Instant;

/// **One real check** — the shape the product writes.
#[derive(Clone)]
struct Check {
    org_id: String,
    target_id: String,
    url: String,
    at: i64,
    ok: bool,
    http_code: Option<i64>,
    latency_ms: Option<i64>,
    error: Option<String>,
    network_ok: Option<bool>,
}

/// **Read the real checks** — the control plane's old shape (the checks of the
/// watched servers, one row per website and per check).
fn real_checks(path: &Path, day: Option<String>) -> Result<Vec<Check>> {
    let conn = Sqlite::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    // **The address that was asked** — the old shape's endpoints.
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
        let website: String = row.get(0)?;
        let at: i64 = row.get(1)?;
        checks.push(Check {
            org_id: String::new(),
            target_id: website.clone(),
            url: addresses
                .get(&website)
                .cloned()
                .unwrap_or_else(|| "https://example.com/".to_string()),
            at,
            ok: row.get::<_, i64>(2)? != 0,
            http_code: row.get(3)?,
            latency_ms: row.get(4)?,
            error: row.get(5)?,
            network_ok: row.get::<_, Option<i64>>(6)?.map(|v| v != 0),
        });
    }

    // **One day** — the rows of that day, if a day was named.
    if let Some(day) = day {
        let start = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let end = start + 86_400;
        checks.retain(|check| check.at >= start && check.at < end);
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
            http_code  INTEGER,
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
                row.http_code,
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

/// **One variant of the shard** — the file, its bytes, and the encodings the
/// writer chose.
struct Shard {
    path: std::path::PathBuf,
    bytes: u64,
    rows: i64,
    write: f64,
}

fn write_shard(
    conn: &Connection,
    out: &Path,
    source: &str,
    key: &str,
    version: &str,
    row_group: Option<i64>,
) -> Result<Shard> {
    let _ = fs::remove_file(out);
    let mut options = String::new();
    if !version.is_empty() {
        options.push_str(&format!(", PARQUET_VERSION '{version}'"));
    }
    if let Some(size) = row_group {
        options.push_str(&format!(", ROW_GROUP_SIZE {size}"));
    }
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM {source} ORDER BY {key})
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD{options})",
        out.to_string_lossy().replace('\'', "''")
    ))?;
    let write = started.elapsed().as_secs_f64();
    let bytes = fs::metadata(out)?.len();
    let rows: i64 = conn.query_row(
        &format!("SELECT count(*) FROM read_parquet('{}')", out.to_string_lossy()),
        [],
        |row| row.get(0),
    )?;
    Ok(Shard {
        path: out.to_path_buf(),
        bytes,
        rows,
        write,
    })
}

/// **The encodings the writer chose** — per column.
fn encodings(conn: &Connection, path: &Path) -> Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, string_agg(DISTINCT encodings, ' | ') AS encodings
         FROM parquet_metadata(?) WHERE row_group_id >= 0
         GROUP BY 1 ORDER BY 1",
    )?;
    let mut rows = stmt.query([path.to_string_lossy().to_string()])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get(1)?));
    }
    Ok(out)
}

/// **The bytes of each column** — what the writer spent on it.
fn column_bytes(conn: &Connection, path: &Path) -> Result<Vec<(String, i64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size), sum(total_uncompressed_size)
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY 2 DESC",
    )?;
    let mut rows = stmt.query([path.to_string_lossy().to_string()])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get(1)?, row.get(2)?));
    }
    Ok(out)
}

/// **The read of one target** — over a tree of shards.
fn read_target(conn: &Connection, glob: &str, target: &str) -> Result<(f64, i64)> {
    let started = Instant::now();
    let rows: i64 = conn.query_row(
        &format!(
            "SELECT count(*) FROM read_parquet([{glob}]) WHERE target_id = '{target}'"
        ),
        [],
        |row| row.get(0),
    )?;
    Ok((started.elapsed().as_secs_f64(), rows))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let control = args.next().unwrap_or_else(|| {
        format!(
            "{}/sumimi-xcmd/instance.sqlite",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    let day = args.next();

    let dir = std::env::temp_dir().join("sumimi-uptime-cold");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;

    let checks = real_checks(Path::new(&control), day)?;
    if checks.is_empty() {
        anyhow::bail!("there are no real checks in {control}");
    }
    let targets: std::collections::BTreeSet<String> =
        checks.iter().map(|c| c.target_id.clone()).collect();
    let moments: std::collections::BTreeSet<i64> = checks.iter().map(|c| c.at).collect();
    let latencies: std::collections::BTreeSet<i64> =
        checks.iter().filter_map(|c| c.latency_ms).collect();
    println!(
        "real checks          {} · {} targets · {} distinct moments · {} distinct latencies",
        checks.len(),
        targets.len(),
        moments.len(),
        latencies.len()
    );
    println!(
        "the dictionary holds rows/5 = {} ⇒ the moments overflow: {} · the latencies overflow: {}",
        checks.len() / 5,
        moments.len() > checks.len() / 5,
        latencies.len() > checks.len() / 5
    );

    let conn = build(&checks)?;
    let per_target_day = (86_400 / 300) as i64;

    let report = |name: &str, shard: &Shard| {
        println!(
            "{name:<24} {:>10} B · {:>6.2} B/row · {:>8.4} s write",
            shard.bytes,
            shard.bytes as f64 / shard.rows as f64,
            shard.write
        );
    };

    for version in ["v1", "v2"] {
        let flag = if version == "v1" { "" } else { "v2" };
        println!("\n=== {version} ===");

        // **One file a day, every target in it.**
        let day_shard = write_shard(
            &conn,
            &dir.join(format!("day_{version}.parquet")),
            "uptime_check",
            "target_id, checked_at",
            flag,
            None,
        )?;
        report("day (default group)", &day_shard);
        for (column, encoding) in encodings(&conn, &day_shard.path)? {
            println!("  {column:<12} {encoding}");
        }
        for (column, compressed, payload) in column_bytes(&conn, &day_shard.path)? {
            println!(
                "  {column:<12} {compressed:>8} B compressed · {payload:>8} B payload · {:.2} B/row",
                compressed as f64 / day_shard.rows as f64
            );
        }

        // **The same file, with a row group of one target's day.**
        let small = write_shard(
            &conn,
            &dir.join(format!("day_rg_{version}.parquet")),
            "uptime_check",
            "target_id, checked_at",
            flag,
            Some(per_target_day),
        )?;
        report("day (one target/group)", &small);

        // **One file a day for each target.**
        let mut total = 0u64;
        let mut count = 0i64;
        let mut target_glob = String::new();
        for (index, target) in targets.iter().enumerate() {
            let shard = write_shard(
                &conn,
                &dir.join(format!("target_{version}_{index}.parquet")),
                &format!("uptime_check WHERE target_id = '{target}'"),
                "checked_at",
                flag,
                None,
            )?;
            total += shard.bytes;
            count += shard.rows;
            target_glob.push_str(&format!(
                "{}{}",
                if target_glob.is_empty() { "" } else { "," },
                format_args!("'{}'", shard.path.to_string_lossy())
            ));
        }
        println!(
            "{:<24} {:>10} B · {:>6.2} B/row",
            "target (one a day)",
            total,
            total as f64 / count as f64
        );

        // **The read of one target** — over the day file and over the tree of
        // the per-target files.
        let target_id = targets.iter().next().unwrap();
        let (time, count) = read_target(
            &conn,
            &format!(
                "'{}'",
                dir.join(format!("day_{version}.parquet")).to_string_lossy()
            ),
            target_id,
        )?;
        println!("read one target       {time:.4} s · {count} rows (the day file)");
        let (time, count) = read_target(&conn, &target_glob, target_id)?;
        println!("read one target       {time:.4} s · {count} rows (the target's own file)");
    }

    // **The latency, quantized** — the column the shard pays the most for,
    // and the one the owner may want to change (16 levels).
    //
    // **The levels are equal buckets** up to the largest latency of the
    // data — the shape of the win, not the final rule.
    {
        let max_latency: i64 = checks
            .iter()
            .filter_map(|check| check.latency_ms)
            .max()
            .unwrap_or(1);
        let out = dir.join("quant.parquet");
        let _ = fs::remove_file(&out);
        conn.execute_batch(&format!(
            "COPY (SELECT target_id, checked_at, ok, http_code, \
                 CASE WHEN latency_ms IS NULL THEN NULL \
                      ELSE least(15, CAST(latency_ms * 16 / {max_latency} AS INTEGER)) END \
                      AS latency_ms, error, network_ok, url \
                 FROM uptime_check ORDER BY target_id, checked_at) \
             TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, PARQUET_VERSION 'v2')",
            out.to_string_lossy().replace('\'', "''")
        ))?;
        let bytes = fs::metadata(&out)?.len();
        println!("\n=== the latency, quantized (16 levels) ===");
        println!(
            "the shard             {:>10} B · {:.2} B/row",
            bytes,
            bytes as f64 / checks.len() as f64
        );
    }

    // **ClickHouse** — the product's own backend, on the same rows.
    //
    // **The table is the product's** (`ORDER BY (target_id, checked_at)` — the
    // uptime's natural key) ⇒ ⇒ so this is the other engine's own shape, not
    // a straw man.
    if let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") {
        let database = std::env::var("SUMIMI_TEST_CLICKHOUSE_DB")
            .unwrap_or_else(|_| "uptime_cold".to_string());
        let ch_dir = dir.join("clickhouse");
        fs::create_dir_all(&ch_dir)?;
        let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
            &url,
            &database,
            &ch_dir,
            None,
            None,
        )?;
        backend.reset()?;
        let rows: Vec<sumimi::service::uptime::UptimeCheck> = checks
            .iter()
            .map(|check| sumimi::service::uptime::UptimeCheck {
                status: if check.ok {
                    sumimi::service::uptime::STATUS_UP
                } else {
                    sumimi::service::uptime::STATUS_DOWN
                },
                http_code: check.http_code.map(|code| code as u16),
                latency_ms: check.latency_ms.map(|latency| latency as u64),
                error: check.error.clone(),
                network_ok: check.network_ok,
                ..sumimi::service::uptime::UptimeCheck::new(
                    &check.target_id,
                    Some(check.url.clone()),
                    chrono::DateTime::from_timestamp(check.at, 0)
                        .map(|moment| moment.naive_utc())
                        .unwrap_or_default(),
                    &check.org_id,
                )
            })
            .collect();
        let started = Instant::now();
        backend.write_uptime_checks(&rows)?;
        let write = started.elapsed().as_secs_f64();
        let bytes = backend.size_bytes()?;
        println!("\n=== clickhouse ===");
        println!(
            "the product's table   {bytes} B ({:.2} B/row) · write {write:.3} s",
            bytes as f64 / rows.len() as f64
        );
    }

    Ok(())
}
