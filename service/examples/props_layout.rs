//! **The layout of the properties' flag — which one, measured.**
//!
//! The question is the owner's: the flag that says "this row carries
//! properties" — is it a **boolean plus an int**, or **one int (0–4) plus an
//! int that stays empty**?
//!
//! | layout | the columns | the values |
//! |---|---|---|
//! | `baseline` | `zero INTEGER` | the overhead — one column that is always zero |
//! | `bool_only` | `has_props BOOLEAN` | today's column, alone |
//! | `bool_int` | `has_props BOOLEAN`, `props_level INTEGER` | `1 + 0` = event, `1 + 1` = session, `1 + 2` = visit |
//! | `bool_int_full` | the same, with the level spelled out | `0` = none, `1` = event, `2` = session, `3` = visit — the boolean beside it says the same thing twice |
//! | `int_only` | `props_level INTEGER` | 0 = none, 1 = event, 2 = session, 3 = visit |
//! | `int01` | `props_level INTEGER` | **only two values** — no session-level and no visit-level properties ever |
//! | `int_int` | `props_level INTEGER`, `props_flags INTEGER` | the same level, and a flags column that is empty for now |
//! | `packed` | `props_packed INTEGER` | the low bits are the level, the high bits are the flags |
//!
//! The table holds **nothing but the flag columns** — DuckDB compresses each
//! column on its own, so a narrow table measures the same bytes a wide one
//! would. The rows are the **real traffic's** (7,344,377), and five percent
//! of them carry properties — either **spread** over the rows or **clustered**
//! in one block (`PROPS_CLUSTER=1`), because the clustering is what makes a
//! row group skippable.
//!
//! Three things are measured, **one process per layout**:
//!
//! - **the hot layer** — the DuckDB file (the file is padded to the block
//!   size, 256 KB, so the differences are read to that resolution);
//! - **the cold layer's shape** — the same table as Parquet with ZSTD, and
//!   **each column's own compressed size**;
//! - **the two filters the read path wants** — "does this row carry
//!   properties", and "the properties of the session kind".
//!
//! ```bash
//! LAYOUT=bool_int cargo run --release --example props_layout -p sumimi-service
//! ```

use std::path::Path;
use std::time::Instant;

use duckdb::Connection;

/// How many rows (`PROPS_EVENTS`) — the real traffic's, by default.
fn events() -> i64 {
    std::env::var("PROPS_EVENTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7_344_377)
}

/// The percent of the rows that carry properties (`PROPS_SHARE`).
fn share() -> i64 {
    std::env::var("PROPS_SHARE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(5)
}

/// **Clustered** (`PROPS_CLUSTER=1`): the properties sit in one block of rows
/// instead of being spread over all of them.
fn clustered() -> bool {
    std::env::var("PROPS_CLUSTER").is_ok()
}

/// Which layout (`LAYOUT`).
fn layout() -> String {
    std::env::var("LAYOUT").unwrap_or_else(|_| "bool_int".to_string())
}

/// The prefix of the file names (`PROPS_PREFIX`).
fn prefix() -> String {
    std::env::var("PROPS_PREFIX").unwrap_or_else(|_| "propslayout".to_string())
}

/// **The condition under which a row carries properties.**
fn has_condition() -> String {
    if clustered() {
        format!("g < {}", events() * share() / 100)
    } else if std::env::var("PROPS_RANDOM").is_ok() {
        // **Scattered**: the properties sit on rows that are all over the
        // table — what real traffic looks like, and the one pattern that no
        // run-length trick can help.
        format!("hash(g) % 100 < {}", share())
    } else {
        format!("g % 100 < {}", share())
    }
}

/// **The table** — the flag columns, and nothing else.
fn ddl(layout: &str) -> String {
    match layout {
        "baseline" => "CREATE TABLE t (zero INTEGER)".to_string(),
        "bool_only" => "CREATE TABLE t (has_props BOOLEAN)".to_string(),
        "bool_int" => "CREATE TABLE t (has_props BOOLEAN, props_level INTEGER)".to_string(),
        "bool_int_full" => "CREATE TABLE t (has_props BOOLEAN, props_level INTEGER)".to_string(),
        "int_only" => "CREATE TABLE t (props_level INTEGER)".to_string(),
        "int01" => "CREATE TABLE t (props_level INTEGER)".to_string(),
        "int01_int" => "CREATE TABLE t (props_level INTEGER, props_mask INTEGER)".to_string(),
        "int_int" => "CREATE TABLE t (props_level INTEGER, props_flags INTEGER)".to_string(),
        "packed" => "CREATE TABLE t (props_packed INTEGER)".to_string(),
        other => panic!("unknown layout: {other}"),
    }
}

/// **The rows** — the flag columns' values.
fn insert(layout: &str) -> String {
    let has = has_condition();
    // The boolean layout: the level is 0 = event, 1 = session, 2 = visit.
    let level = match layout {
        "bool_int" => format!("CASE WHEN {has} THEN (g % 3) ELSE 0 END"),
        // **The same layout with the level spelled out**: 0 = none, 1 = event,
        // 2 = session, 3 = visit — the level column carries the "has" bit by
        // itself, so the boolean beside it says the same thing twice.
        "bool_int_full" => format!("CASE WHEN {has} THEN 1 + (g % 3) ELSE 0 END"),
        // **Only two values**: no session-level and no visit-level properties
        // ever — the column is a boolean stored as an integer.
        "int01" | "int01_int" => format!("CASE WHEN {has} THEN 1 ELSE 0 END"),
        // The int layouts: 0 = none, 1 = event, 2 = session, 3 = visit.
        _ => format!("CASE WHEN {has} THEN 1 + (g % 3) ELSE 0 END"),
    };
    let values = match layout {
        "baseline" => "0".to_string(),
        "bool_only" => has.clone(),
        "bool_int" | "bool_int_full" => format!("{has}, {level}"),
        "int_only" => level.clone(),
        "int01" => level.clone(),
        "int01_int" => format!("{level}, 0"),
        "int_int" => format!("{level}, 0"),
        "packed" => level.clone(),
        other => panic!("unknown layout: {other}"),
    };
    format!(
        "INSERT INTO t SELECT {values} FROM range({events}) t(g);",
        events = events(),
    )
}

/// **The filters** — the read path's two questions.
///
/// They are the same two questions in every layout, so the numbers can be
/// compared: "does this row carry properties" and "the properties of the
/// session kind" (one third of the rows that carry any).
fn filters(layout: &str) -> Vec<(&'static str, String)> {
    match layout {
        "baseline" => Vec::new(),
        "bool_only" => vec![("has", "has_props".to_string())],
        "bool_int" => vec![
            ("has", "has_props".to_string()),
            ("level", "props_level = 1".to_string()),
            ("both", "has_props AND props_level = 1".to_string()),
        ],
        "bool_int_full" => vec![
            ("has", "has_props".to_string()),
            ("level", "props_level = 2".to_string()),
            ("both", "has_props AND props_level = 2".to_string()),
        ],
        "int_only" | "int_int" => vec![
            ("has", "props_level > 0".to_string()),
            ("level", "props_level = 2".to_string()),
            ("both", "props_level = 2".to_string()),
        ],
        "int01" => vec![("has", "props_level > 0".to_string())],
        "int01_int" => vec![("has", "props_level > 0".to_string())],
        "packed" => vec![
            ("has", "props_packed > 0".to_string()),
            ("level", "(props_packed & 3) = 2".to_string()),
        ],
        other => panic!("unknown layout: {other}"),
    }
}

/// The size of a file, in bytes.
fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// The middle of a list of times — the mean is at the mercy of one round.
fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[times.len() / 2]
}

fn main() -> anyhow::Result<()> {
    let layout = layout();
    let database = format!("/tmp/{}_{layout}.duckdb", prefix());
    let parquet = format!("/tmp/{}_{layout}.parquet", prefix());
    let _ = std::fs::remove_file(&database);
    let _ = std::fs::remove_file(&parquet);

    let conn = Connection::open(&database)?;
    conn.execute_batch(&ddl(&layout))?;
    conn.execute_batch(&insert(&layout))?;

    // The cold layer's shape: Parquet with ZSTD, the way the shards are written.
    conn.execute_batch(&format!(
        "COPY t TO '{parquet}' (FORMAT PARQUET, COMPRESSION ZSTD);"
    ))?;

    // **Each column's own compressed size** — the Parquet footer has it.
    let mut columns = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT path_in_schema, sum(total_compressed_size), sum(total_uncompressed_size) \
             FROM parquet_metadata(?) GROUP BY 1 ORDER BY 1",
        )?;
        let mut rows = stmt.query([parquet.as_str()])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let compressed: i64 = row.get(1)?;
            let uncompressed: i64 = row.get(2)?;
            columns.push((name, compressed, uncompressed));
        }
    }

    // The filters — the median of five rounds.
    let mut timings = Vec::new();
    for (name, condition) in filters(&layout) {
        let mut times = Vec::new();
        let mut matched = 0i64;
        for _ in 0..5 {
            let started = Instant::now();
            let count: i64 = conn.query_row(
                &format!("SELECT count(*) FROM t WHERE {condition}"),
                [],
                |row| row.get(0),
            )?;
            times.push(started.elapsed().as_secs_f64() * 1000.0);
            matched = count;
        }
        timings.push((name, condition, median(times), matched));
    }

    // The plain scan — what the filters are measured against.
    let mut scan_times = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let _: i64 = conn.query_row("SELECT count(*) FROM t", [], |row| row.get(0))?;
        scan_times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    let scan = median(scan_times);

    conn.execute_batch("CHECKPOINT")?;
    drop(conn);

    let hot = size_of(Path::new(&database));
    let cold = size_of(Path::new(&parquet));
    let row_count = events();

    println!("layout          {layout}");
    println!("rows            {row_count}");
    println!(
        "hot  duckdb     {hot} B  ({:.3} B/row)",
        hot as f64 / row_count as f64
    );
    println!(
        "cold parquet    {cold} B  ({:.4} B/row)",
        cold as f64 / row_count as f64
    );
    for (name, compressed, uncompressed) in &columns {
        println!(
            "cold column     {name:<14} {compressed:>9} B  ({:.4} B/row)   raw {uncompressed}",
            *compressed as f64 / row_count as f64
        );
    }
    println!("scan            {scan:.2} ms");
    for (name, condition, time, matched) in timings {
        println!("filter {name:<10} {time:>7.2} ms   rows {matched:<8}   {condition}");
    }
    Ok(())
}
