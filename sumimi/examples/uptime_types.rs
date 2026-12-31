//! **The latency column's width — int16, int32, int64, measured.**
//!
//! The question is the owner's: the latency column is the bottleneck of the
//! uptime's file, so does a **narrower type** make it smaller? And the
//! comparison has to be on **four axes** — memory, storage, read, write —
//! and on data that fits the bound (0–65 535 ms), or the answer is a fiction.
//!
//! Each axis is measured **where it happens**:
//!
//! | the layer | what it is | where the width shows up |
//! |---|---|---|
//! | **SQLite** | the hot layer's control plane (the product's today) | the file's bytes, the read |
//! | **DuckDB** | the analysis engine | the file's bytes, the value vector |
//! | **Parquet** | the cold tier's file | the file's bytes, the read |
//!
//! **One process per case**, on purpose: the memory is the process's, and a
//! case that ran after another one would inherit its pages. The peak RSS is
//! read by the caller (`/usr/bin/time -l`).
//!
//! ```bash
//! cargo build --release --example uptime_types -p sumimi-service
//! ./target/release/examples/uptime_types /tmp/uptime_new duckdb:int16
//! ./target/release/examples/uptime_types /tmp/uptime_new parquet:int16
//! ./target/release/examples/uptime_types /tmp/uptime_new sqlite
//! ./target/release/examples/uptime_types /tmp/uptime_new profile
//! ```

use anyhow::Result;
use duckdb::Connection;
use sumimi::service::storage::Storage;
use std::fs;
use std::path::Path;
use std::time::Instant;

/// **The org the checks belong to** — the example's own.
const ORG: &str = "example-org";


/// **The CSV's columns** — the latency comes in as text because it can be
/// empty (the request never came back).
const CSV_COLUMNS: &str = "columns = {'target_id': 'VARCHAR', 'url': 'VARCHAR', 'at_us': 'BIGINT', 'ok': 'INTEGER', 'status': 'VARCHAR', 'latency_ms': 'VARCHAR', 'error': 'VARCHAR', 'network_ok': 'VARCHAR'}";

/// **The three widths**, as SQL types.
///
/// The narrow one is **unsigned**: the bound is 0–65 535, and a *signed* 16-bit
/// integer stops at 32 767 — the data has rows above it.
fn sql_type(width: &str) -> &'static str {
    match width {
        "int16" => "USMALLINT",
        "int32" => "INTEGER",
        "int64" => "BIGINT",
        other => panic!("unknown width {other}"),
    }
}

/// **Fetch a column into a Rust vector** — the memory the *caller* holds.
macro_rules! fetch {
    ($conn:expr, $ty:ty) => {{
        let mut stmt = $conn.prepare("SELECT latency_ms FROM uptime_target_check")?;
        let mut rows = stmt.query([])?;
        let mut values: Vec<$ty> = Vec::with_capacity(1_000_000);
        while let Some(row) = rows.next()? {
            values.push(row.get::<_, Option<$ty>>(0)?.unwrap_or_default());
        }
        values
    }};
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("the directory with uptime.csv");
    let case = args.next().expect("a case");
    let csv = Path::new(&dir).join("uptime.csv");
    match case.as_str() {
        "profile" => profile(&csv),
        "sqlite" => sqlite(&csv),
        "sqliteflag" => sqlite_flag(&csv),
        "sqlitequant" => sqlite_quant(&csv),
        "sqlitecount" => sqlite_count(&dir),
        "clickhouse" => clickhouse(&dir),
        "zstd" => zstd(&dir),
        "pointread" => point_read(&dir),
        c if c.starts_with("ratio:") => ratio(Path::new(c.trim_start_matches("ratio:"))),
        "shuffle" => shuffle(&dir),
        "nodict" => nodict(&dir),
        "entropy" => entropy(&dir),
        c if c.starts_with("enc:") => encoding(&dir, c.trim_start_matches("enc:")),
        "flag" => flag(&dir),
        "quant" => quant(&dir),
        "chart" => chart(&dir),
        "chartscale" => chart_scale(&dir),
        "sorted" => sorted(&dir),
        c if c.starts_with("at:") => at_unit(&dir, c.trim_start_matches("at:")),
        c if c.starts_with("lat:") => lat_unit(&dir, c.trim_start_matches("lat:").parse().unwrap()),
        c if c.starts_with("rg:") => row_group(&dir, c.trim_start_matches("rg:").parse().unwrap()),
        c if c.starts_with("duckdb:") => duckdb(&dir, &csv, c.trim_start_matches("duckdb:")),
        c if c.starts_with("parquet:") => parquet(&dir, c.trim_start_matches("parquet:")),
        other => panic!("unknown case {other}"),
    }
}

/// **The shape of the data** — what the values themselves look like, and what
/// SQLite's storage would pay for them (the serial type follows the
/// magnitude: one byte under 128, two under 32 768, three under 8 388 608).
fn profile(csv: &Path) -> Result<()> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(&format!(
        "CREATE TABLE lat AS SELECT NULLIF(latency_ms, '')::BIGINT AS v FROM read_csv('{}', header = true, {CSV_COLUMNS})",
        csv.display()
    ))?;
    let mut stmt = conn.prepare(
        "SELECT count(*), count(v), min(v), max(v),
                count(*) FILTER (WHERE v <= 127),
                count(*) FILTER (WHERE v > 127 AND v <= 32767),
                count(*) FILTER (WHERE v > 32767),
                quantile_cont(v, 0.5), quantile_cont(v, 0.99), quantile_cont(v, 0.999)
         FROM lat",
    )?;
    let row = stmt.query_row([], |r| {
        Ok((
            r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?,
            r.get::<_, f64>(7)?, r.get::<_, f64>(8)?, r.get::<_, f64>(9)?,
        ))
    })?;
    let (rows, values, min, max, band1, band2, band3, p50, p99, p999) = row;
    // **The serial types** — one byte of header per value, plus the payload.
    let sqlite_bytes = (band1 * 2 + band2 * 3 + band3 * 4) as f64;
    println!("rows                {rows}");
    println!("values              {values} (nulls: {})", rows - values);
    println!("min / max           {min} / {max}");
    println!("median / p99 / p999 {p50} / {p99} / {p999}");
    println!("band <= 127         {band1} ({:.2}%)", 100.0 * band1 as f64 / values as f64);
    println!("band <= 32 767      {band2} ({:.2}%)", 100.0 * band2 as f64 / values as f64);
    println!("band <= 65 535      {band3} ({:.2}%)", 100.0 * band3 as f64 / values as f64);
    println!("sqlite bytes/value  {:.3} (the header byte counts)", sqlite_bytes / values as f64);
    Ok(())
}

/// **The analysis engine** — the table as DuckDB holds it.
fn duckdb(dir: &str, csv: &Path, width: &str) -> Result<()> {
    let db = Path::new(dir).join("types.duckdb");
    let _ = fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    let ty = sql_type(width);

    let started = Instant::now();
    conn.execute_batch(&format!(
        "CREATE TABLE uptime_target_check AS
         SELECT target_id, url, make_timestamp(at_us) AS at, ok::BOOLEAN AS ok,
                NULLIF(status, '')::SMALLINT AS status, NULLIF(latency_ms, '')::{ty} AS latency_ms,
                NULLIF(error, '') AS error, NULLIF(network_ok, '')::BOOLEAN AS network_ok
         FROM read_csv('{}', header = true, {CSV_COLUMNS})",
        csv.display()
    ))?;
    let load = started.elapsed();
    let file_bytes = fs::metadata(&db)?.len();

    // **The scan** — the whole column, aggregated.
    let started = Instant::now();
    let (rows, sum) = conn.query_row(
        "SELECT count(*), sum(latency_ms) FROM uptime_target_check",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
    )?;
    let scan = started.elapsed();

    // **The value vector** — what the caller holds in memory.
    let started = Instant::now();
    let (count, vec_bytes) = match width {
        "int16" => { let v = fetch!(conn, u16); (v.len(), v.capacity() * 2) }
        "int32" => { let v = fetch!(conn, i32); (v.len(), v.capacity() * 4) }
        _ => { let v = fetch!(conn, i64); (v.len(), v.capacity() * 8) }
    };
    let fetch = started.elapsed();

    // **The engine's own memory** — the buffer manager, after the scan.
    let mut stmt = conn.prepare("SELECT tag, memory_usage_bytes FROM duckdb_memory()")?;
    let mut memory = String::new();
    let mut rows_iter = stmt.query([])?;
    while let Some(row) = rows_iter.next()? {
        memory.push_str(&format!("{}={} ", row.get::<_, String>(0)?, row.get::<_, i64>(1)?));
    }

    println!("type                {ty}");
    println!("load                {:.3} s", load.as_secs_f64());
    println!("file                {file_bytes} B");
    println!("scan                {:.3} s ({rows} rows, sum {sum:?})", scan.as_secs_f64());
    println!("fetch column        {:.3} s ({count} values, {vec_bytes} B in the caller)", fetch.as_secs_f64());
    println!("engine memory       {memory}");
    Ok(())
}

/// **The cold tier's file** — the same rows, written as Parquet.
fn parquet(dir: &str, width: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let ty = sql_type(width);
    let out = Path::new(dir).join(format!("latency_{width}.parquet"));
    let _ = fs::remove_file(&out);

    // **The three switches** — ZSTD at level 19, the format v2 (so the
    // writer may use the delta encodings), and no bloom filter.
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms::{ty} AS latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    let write = started.elapsed();
    let file_bytes = fs::metadata(&out)?.len();

    // **The column's own bytes** — the chunk sizes.
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size), sum(total_uncompressed_size)
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY 1",
    )?;
    let mut chunks = stmt.query([out.to_str().unwrap()])?;
    let mut latency = (0i64, 0i64);
    let mut payload = 0i64;
    while let Some(row) = chunks.next()? {
        let name: String = row.get(0)?;
        let compressed: i64 = row.get(1)?;
        let uncompressed: i64 = row.get(2)?;
        payload += uncompressed;
        if name == "latency_ms" {
            latency = (compressed, uncompressed);
        }
        println!("column {name:<12} {compressed:>10} B compressed · {uncompressed:>10} B payload");
    }

    // **The read** — the column alone, and then everything.
    let started = Instant::now();
    let sum: Option<i64> = conn.query_row(
        &format!("SELECT sum(latency_ms) FROM read_parquet('{}')", out.display()),
        [],
        |r| r.get(0),
    )?;
    let read_column = started.elapsed();

    let started = Instant::now();
    let touched: i64 = conn.query_row(
        &format!(
            "SELECT count(target_id) + count(url) + count(\"at\") + count(ok) + count(status) + count(latency_ms) + count(error) + count(network_ok)
             FROM read_parquet('{}')",
            out.display()
        ),
        [],
        |r| r.get(0),
    )?;
    let read_all = started.elapsed();

    // **The type the reader gives back** — the file says uint16, but the
    // writer widened it, so the reader may hand back something wider.
    let read_type: String = conn.query_row(
        &format!("SELECT typeof(latency_ms) FROM read_parquet('{}') LIMIT 1", out.display()),
        [],
        |r| r.get(0),
    )?;

    println!("type                {ty}");
    println!("write               {:.3} s", write.as_secs_f64());
    println!("file                {file_bytes} B");
    println!("latency column      {} B compressed · {} B payload ({:.3} B/value)", latency.0, latency.1, latency.1 as f64 / 993_600.0);
    println!("payload total       {payload} B");
    println!("read column         {:.3} s (sum {sum:?})", read_column.as_secs_f64());
    println!("read all columns    {:.3} s ({touched} values touched)", read_all.as_secs_f64());
    println!("read back as        {read_type}");
    Ok(())
}

/// **The control** — the same values, with the **adjacency destroyed**.
///
/// The rows are the realistic ones, but the latency values are permuted
/// among the non-null slots. So the distribution is *identical* and only the
/// order changes: the difference between the two files is exactly what the
/// correlation is worth.
fn shuffle(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join("latency_shuffled.parquet");
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (WITH base AS (SELECT *, row_number() OVER () AS rn FROM uptime_target_check),
                    keyed AS (SELECT rn, latency_ms, random() AS k FROM base WHERE latency_ms IS NOT NULL),
                    perm AS (SELECT rn, latency_ms, row_number() OVER (ORDER BY k) AS prn FROM keyed)
               SELECT b.target_id, b.url, b.\"at\", b.ok, b.status,
                      COALESCE(p.latency_ms, b.latency_ms) AS latency_ms, b.error, b.network_ok
               FROM base b
               LEFT JOIN perm p ON p.rn = b.rn
               ORDER BY b.\"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("shuffled            {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The compression ratio of a file** — the payload (what the columns hold
/// before compression) against the file on disk, and against the logical row
/// (the CSV line, which is what the row costs before anything is stored).
fn ratio(file: &Path) -> Result<()> {
    let conn = Connection::open_in_memory()?;
    let path = file.to_str().unwrap().to_string();
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size), sum(total_uncompressed_size)
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY 2 DESC",
    )?;
    let mut chunks = stmt.query([&path])?;
    let file_bytes = fs::metadata(file)?.len();
    let mut payload = 0i64;
    let mut compressed = 0i64;
    while let Some(row) = chunks.next()? {
        let name: String = row.get(0)?;
        let c: i64 = row.get(1)?;
        let u: i64 = row.get(2)?;
        payload += u;
        compressed += c;
        println!("column {name:<12} {c:>10} B compressed · {u:>10} B payload");
    }
    // **The logical row** — the CSV line.
    let csv = file.parent().unwrap().join("uptime.csv");
    let mut logical = 0i64;
    let mut rows = 0i64;
    if let Ok(text) = fs::read_to_string(&csv) {
        for line in text.lines().skip(1) {
            logical += line.len() as i64 + 1;
            rows += 1;
        }
    }
    println!("file                {file_bytes} B");
    println!("payload             {payload} B (the columns before compression)");
    println!("compressed columns  {compressed} B");
    println!("ratio payload/file  {:.2}×", payload as f64 / file_bytes as f64);
    if rows > 0 {
        println!("logical row         {:.1} B ⇒ {:.1}× the file", logical as f64 / rows as f64, logical as f64 / file_bytes as f64);
    }
    Ok(())
}

/// **The same file without the dictionary** — the one knob that changes what
/// the writer does with a column: `DICTIONARY_SIZE_LIMIT 0` turns the
/// dictionary off, so in v2 the integer columns fall through to the delta
/// encodings.
fn nodict(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join("latency_nodict.parquet");
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2',
                  WRITE_BLOOM_FILTER false, DICTIONARY_SIZE_LIMIT 0)",
        out.display()
    ))?;
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The same rows, sorted by the target first** — the cold tier's sort key
/// for the events table is the entity and then the time ("visit_id,
/// event_id"). The uptime's equivalent is (target_id, at): each target's
/// series becomes contiguous, so the deltas inside a series are the regular
/// ones and the jumps between targets stop.
fn sorted(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join("latency_sorted.parquet");
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY target_id, \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The same rows with the time column in another unit** — the check's
/// moment. The product's hot layer keeps it in seconds; the cold tier casts
/// it to a microsecond timestamp, and the delta encoding pays for the unit.
fn at_unit(dir: &str, unit: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join(format!("at_{unit}.parquet"));
    let _ = fs::remove_file(&out);
    let column = match unit {
        "us" => "\"at\"",
        "ms" => "epoch_ms(\"at\")::BIGINT AS at",
        "tms" => "CAST(\"at\" AS TIMESTAMP_MS) AS at",
        _ => "epoch(\"at\")::BIGINT AS at",
    };
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, {column}, ok, status, latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("unit                {unit}");
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The same rows with the latency in a coarser unit** — the value's
/// granularity. A smaller number means fewer distinct values per row group,
/// a smaller dictionary, and fewer bits per index.
fn lat_unit(dir: &str, divisor: u32) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join(format!("latency_div{divisor}.parquet"));
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, (latency_ms / {divisor})::BIGINT AS latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("divisor            {divisor}");
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The same rows with a different row group size** — the dictionary is
/// written **per row group**, so a smaller row group holds fewer distinct
/// values and the index (which is bit-packed) gets narrower. The cost on the
/// other side: more row groups, more dictionaries, more footers.
fn row_group(dir: &str, rows: u64) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join(format!("rg_{rows}.parquet"));
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2',
                  WRITE_BLOOM_FILTER false, ROW_GROUP_SIZE {rows})",
        out.display()
    ))?;
    println!("row group           {rows} rows");
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}


/// **The floor** — the order-0 entropy (what a perfect dictionary or a
/// frame-of-reference code could reach) and the order-1 entropy (what a
/// perfect delta could reach).
fn entropy(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let mut stmt = conn.prepare(
        "WITH d AS (SELECT latency_ms - lag(latency_ms) OVER (ORDER BY \"at\", target_id) AS delta
                    FROM uptime_target_check)
         SELECT (SELECT count(latency_ms) FROM uptime_target_check),
                (SELECT entropy(latency_ms) FROM uptime_target_check),
                (SELECT entropy(delta) FROM d),
                (SELECT count(DISTINCT latency_ms) FROM uptime_target_check)",
    )?;
    let row = stmt.query_row([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, i64>(3)?))
    })?;
    let (n, order0, order1, distinct) = row;
    println!("values              {n}");
    println!("distinct            {distinct}");
    println!("order-0 entropy     {order0:.3} bit/value ⇒ {:.0} B for the column", n as f64 * order0 / 8.0);
    println!("order-1 entropy     {order1:.3} bit/value ⇒ {:.0} B for the column", n as f64 * order1 / 8.0);
    println!("now (dictionary)    12 bit/value ⇒ 1 490 000 B");
    Ok(())
}

/// **The three encodings, head to head** — the same column, written three
/// ways:
///
/// - `plain` — the values as they are (v1 + the dictionary off);
/// - `delta` — the deltas, bit-packed with a frame of reference (v2 + the
///   dictionary off);
/// - `dict` — the dictionary, whose indices are bit-packed (v2, the default).
fn encoding(dir: &str, mode: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join(format!("enc_{mode}.parquet"));
    let _ = fs::remove_file(&out);
    // **The type of the column** — the plain encoding stores the values raw,
    // so this is the one place where the width really pays.
    let (options, column) = match mode {
        "plain" => ("PARQUET_VERSION 'v1', DICTIONARY_SIZE_LIMIT 0", "latency_ms"),
        "plain32" => ("PARQUET_VERSION 'v1', DICTIONARY_SIZE_LIMIT 0", "latency_ms::INTEGER AS latency_ms"),
        "plain16" => ("PARQUET_VERSION 'v1', DICTIONARY_SIZE_LIMIT 0", "latency_ms::USMALLINT AS latency_ms"),
        "delta" => ("PARQUET_VERSION 'v2', DICTIONARY_SIZE_LIMIT 0", "latency_ms"),
        "delta32" => ("PARQUET_VERSION 'v2', DICTIONARY_SIZE_LIMIT 0", "latency_ms::INTEGER AS latency_ms"),
        _ => ("PARQUET_VERSION 'v2'", "latency_ms"),
    };
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, {column}, error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, WRITE_BLOOM_FILTER false, {options})",
        out.display()
    ))?;
    println!("mode                {mode}");
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The flag** — the web analytic's shape: a small integer that says what
/// kind of row this is (there it is four bits, sixteen states).
///
/// For the uptime the flag would say what happened to the check: it
/// answered, it answered badly, we were offline, the request never came
/// back. That replaces `ok` and `network_ok`.
///
/// Four states fit in two bits; the web analytic uses four bits because its
/// flag has to say which level of property the row carries.
fn flag(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join("with_flag.parquet");
    let _ = fs::remove_file(&out);
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\",
                CASE WHEN ok = 1 THEN 0
                     WHEN network_ok = 0 THEN 1
                     WHEN status IS NULL THEN 2
                     ELSE 3 END AS flags,
                status, latency_ms, error
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **The hot layer with the flag** — the same rows, with `ok` and
/// `network_ok` replaced by one small integer.
fn sqlite_flag(csv: &Path) -> Result<()> {
    let dir = csv.parent().expect("a directory");
    let db = dir.join("types_flag.sqlite");
    let _ = fs::remove_file(&db);
    let conn = rusqlite::Connection::open(&db)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch(
        "CREATE TABLE uptime_target_check (
            id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
            flags INTEGER NOT NULL, status INTEGER, latency_ms INTEGER, error TEXT);
         CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
    )?;
    let started = Instant::now();
    let text = fs::read_to_string(csv)?;
    let mut insert = conn.prepare(
        "INSERT INTO uptime_target_check (target_id, url, at, flags, status, latency_ms, error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut rows = 0i64;
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() != 8 {
            continue;
        }
        fn empty(v: &str) -> Option<&str> {
            if v.is_empty() { None } else { Some(v) }
        }
        let at: i64 = f[2].parse()?;
        let ok: i64 = f[3].parse()?;
        let status = empty(f[4]);
        let network_ok = empty(f[7]);
        // **Four states** — the web analytic's flag is four bits because it
        // has to say which level of property the row carries.
        let flags = if ok == 1 {
            0
        } else if network_ok == Some("0") {
            1
        } else if status.is_none() {
            2
        } else {
            3
        };
        insert.execute(rusqlite::params![
            f[0], f[1], at / 1_000_000, flags,
            status.map(|v| v.parse::<i64>()).transpose()?,
            empty(f[5]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[6]),
        ])?;
        rows += 1;
    }
    let insert = started.elapsed();
    conn.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;
    let file_bytes = fs::metadata(&db)?.len();
    println!("rows                {rows}");
    println!("file                {file_bytes} B ({:.1} B/row)", file_bytes as f64 / rows as f64);
    println!("insert              {:.3} s", insert.as_secs_f64());
    Ok(())
}

/// **The quantized latency** — sixteen levels instead of the exact
/// milliseconds.
///
/// The levels are a log-ish scale (5 ms, 10, 20, 50, 100, 200, 500, 1 s,
/// 2 s, 5 s, 10 s, 20 s, 30 s, 45 s, 60 s, and everything above) ⇒ ⇒ the
/// code is four bits ⇒ ⇒ and the exact number is gone.
fn quant(dir: &str) -> Result<()> {
    quant_shape(dir, "separate")?;
    quant_shape(dir, "one")?;
    Ok(())
}

/// **The quantized latency** — sixteen levels, and (in the "one" shape) the
/// flag packed into the same byte.
fn quant_shape(dir: &str, shape: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join(format!("quantized_{shape}.parquet"));
    let _ = fs::remove_file(&out);
    // **The level** — sixteen steps of a log-ish scale: 5 ms, 10, 20, 50,
    // 100, 200, 500, 1 s, 2 s, 5 s, 10 s, 20 s, 30 s, 45 s, 60 s, and
    // everything above.
    let level = "CASE
                  WHEN latency_ms IS NULL THEN NULL
                  WHEN latency_ms < 5 THEN 0
                  WHEN latency_ms < 10 THEN 1
                  WHEN latency_ms < 20 THEN 2
                  WHEN latency_ms < 50 THEN 3
                  WHEN latency_ms < 100 THEN 4
                  WHEN latency_ms < 200 THEN 5
                  WHEN latency_ms < 500 THEN 6
                  WHEN latency_ms < 1000 THEN 7
                  WHEN latency_ms < 2000 THEN 8
                  WHEN latency_ms < 5000 THEN 9
                  WHEN latency_ms < 10000 THEN 10
                  WHEN latency_ms < 20000 THEN 11
                  WHEN latency_ms < 30000 THEN 12
                  WHEN latency_ms < 45000 THEN 13
                  WHEN latency_ms < 60000 THEN 14
                  ELSE 15 END";
    // **The shape** — "separate" keeps the two booleans and adds the level;
    // "one" packs the flag and the level into a single byte.
    let (columns, computed) = if shape == "one" {
        (
            "target_id, url, \"at\", __computed AS state, status, error",
            format!(
                "(CASE WHEN ok = 1 THEN 0 WHEN network_ok = 0 THEN 1 WHEN status IS NULL THEN 2 ELSE 3 END)
                 | ({level} << 2)",
                level = level
            ),
        )
    } else {
        (
            "target_id, url, \"at\", ok, status, __computed AS latency_level, error, network_ok",
            level.to_string(),
        )
    };
    let started = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT {columns} FROM (SELECT *, {computed} AS __computed FROM uptime_target_check) ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    println!("shape               {shape}");
    println!("write               {:.3} s", started.elapsed().as_secs_f64());
    println!("file                {:>12} B", fs::metadata(&out)?.len());
    Ok(())
}

/// **One row of the CSV** — the target, the address, the moment, the answer
/// and the two that say whose fault it was.
type QuantRow = (
    String,
    String,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

/// **The cost of the compression level** — the write and the read, for the
/// settings the cold tier could use.
///
/// **The write happens once** (the shard of a day) and **the read happens
/// every time a report asks** ⇒ ⇒ ⇒ so the two are measured apart ⇒ ⇒ ⇒.
///
/// The four settings: the one the cold tier writes today, the same with the
/// level turned up, and both of those with parquet v2 (the delta
/// encodings).
fn zstd(dir: &str) -> Result<()> {
    let dir = Path::new(dir);
    let source = dir.join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let settings = [
        ("the cold tier today", "COMPRESSION ZSTD"),
        ("the level up", "COMPRESSION ZSTD, COMPRESSION_LEVEL 19"),
        ("v2", "COMPRESSION ZSTD, PARQUET_VERSION 'v2'"),
        ("v2 and the level up", "COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2'"),
    ];
    println!();
    for (label, options) in settings {
        let out = dir.join(format!("zstd_{}.parquet", label.replace(' ', "_")));
        let _ = fs::remove_file(&out);
        // **The write** — the shard of a day, written once.
        let started = Instant::now();
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM uptime_target_check ORDER BY target_id, \"at\")
             TO '{}' (FORMAT PARQUET, {options})",
            out.display()
        ))?;
        let write = started.elapsed().as_secs_f64() * 1000.0;
        let bytes = fs::metadata(&out)?.len();

        // **The read** — the scan a report makes over the shard. Five rounds,
        // the median: the machine is not quiet.
        let mut times = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let mut stmt = conn.prepare(&format!(
                "SELECT count(*), sum(latency_ms) FROM read_parquet('{}')",
                out.display()
            ))?;
            let mut out_rows = stmt.query([])?;
            while out_rows.next()?.is_some() {}
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "{label:<22} {bytes:>10} B ({:.2} B a check) · the write {write:>8.1} ms · the scan {:>8.1} ms (median of 5)",
            bytes as f64 / 993_600.0,
            times[2]
        );
    }
    Ok(())
}

/// **ClickHouse against DuckDB** — the same rows, the two engines, the bytes.
///
/// The rows go in through **the product's own backends** ⇒ ⇒ the table is the
/// one the product makes ⇒ ⇒ (the MergeTree with its codecs, the DuckDB
/// table in its file) ⇒ ⇒ ⇒ and the bytes are what is on the disk afterwards
/// ⇒ ⇒ ⇒.
///
/// The ClickHouse server comes from `SUMIMI_TEST_CLICKHOUSE` ⇒ ⇒ the server
/// is the one the tests use ⇒ ⇒ ⇒.
fn clickhouse(dir: &str) -> Result<()> {
    let url = std::env::var("SUMIMI_TEST_CLICKHOUSE")
        .expect("SUMIMI_TEST_CLICKHOUSE — the server the tests use");
    let dir = Path::new(dir);
    let rows = read_checks(&dir.join("uptime.csv"));
    println!("rows                {}", rows.len());

    // **ClickHouse** — the product's backend, the product's table.
    let ch_dir = dir.join("clickhouse");
    fs::create_dir_all(&ch_dir)?;
    // **The database** — so a table written by hand (with other codecs) can
    // be measured against the product's own.
    let database = std::env::var("SUMIMI_TEST_CLICKHOUSE_DB")
        .unwrap_or_else(|_| "uptime_measure".to_string());
    let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
        &url,
        &database,
        &ch_dir,
        None,
        None,
    )?;
    // **The reset drops the tables and makes the product's own** — unless
    // the table is already there with other codecs, which is the point of
    // the `KEEP` switch.
    if std::env::var("SUMIMI_TEST_CLICKHOUSE_KEEP").is_err() {
        backend.reset()?;
    }
    let started = Instant::now();
    backend.write_uptime_checks(&rows)?;
    let write = started.elapsed();
    let ch_bytes = backend.size_bytes()?;
    let first = rows.first().map(|check| check.target_id.clone()).unwrap_or_default();
    let ch_rows = backend.uptime_checks(ORG, &first, 0, 1_000_000)?.len();

    // **DuckDB** — the same rows, the product's backend, the product's file.
    let duck_path = dir.join("clickhouse_duck.duckdb");
    let _ = fs::remove_file(&duck_path);
    let duck = sumimi::service::pool::Db::open(&duck_path, "256MB")?;
    let started = Instant::now();
    duck.write_uptime_checks(&rows)?;
    let write_duck = started.elapsed();
    duck.with_connection(|conn| {
        conn.execute_batch("CHECKPOINT")?;
        Ok(())
    })?;
    let (duck_on_disk, duck_used) = sumimi::service::db::file_bytes(&duck_path)?;
    // **The empty file** — DuckDB's own fixed part, which is not the rows.
    let empty_path = dir.join("clickhouse_duck_empty.duckdb");
    let _ = fs::remove_file(&empty_path);
    let empty = sumimi::service::pool::Db::open(&empty_path, "256MB")?;
    empty.with_connection(|conn| {
        conn.execute_batch("CHECKPOINT")?;
        Ok(())
    })?;
    let (_, empty_used) = sumimi::service::db::file_bytes(&empty_path)?;

    let duck_rows = duck.uptime_checks(ORG, &first, 0, 1_000_000)?.len();
    let duck_data = duck_used.saturating_sub(empty_used);

    // **Our parquet** — the cold tier's own writer: ZSTD, and the rows
    // ordered by the key (so a row group is one target's day).
    let shard = dir.join("checks_shard.parquet");
    let _ = fs::remove_file(&shard);
    duck.with_connection(|conn| {
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM uptime_check ORDER BY target_id, checked_at)
             TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD)",
            shard.display()
        ))?;
        Ok(())
    })?;
    let parquet_bytes = fs::metadata(&shard)?.len();

    println!();
    println!("the write            clickhouse {:.3} s · duckdb {:.3} s", write.as_secs_f64(), write_duck.as_secs_f64());
    println!("the rows back        clickhouse {ch_rows} · duckdb {duck_rows}");
    println!();
    println!("clickhouse           {ch_bytes} B on the disk ({:.2} B a check)", ch_bytes as f64 / rows.len() as f64);
    println!("duckdb               {duck_on_disk} B on the disk, {duck_used} B of data ({:.2} B a check)", duck_used as f64 / rows.len() as f64);
    println!("  the empty file     {empty_used} B — DuckDB's own");
    println!("  the rows           {duck_data} B ({:.2} B a check)", duck_data as f64 / rows.len() as f64);
    println!("our parquet         {parquet_bytes} B ({:.2} B a check)", parquet_bytes as f64 / rows.len() as f64);
    println!();
    println!(
        "our parquet is {:.1}% of clickhouse's bytes",
        100.0 * parquet_bytes as f64 / ch_bytes.max(1) as f64
    );
    println!(
        "clickhouse is {:.1}% of duckdb's rows",
        100.0 * ch_bytes as f64 / duck_data.max(1) as f64
    );
    Ok(())
}

/// **The checks of the CSV** — the same shape the product writes.
fn read_checks(csv: &Path) -> Vec<sumimi::service::uptime::UptimeCheck> {
    let text = fs::read_to_string(csv).expect("the csv");
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() != 8 {
            continue;
        }
        fn empty(v: &str) -> Option<&str> {
            if v.is_empty() { None } else { Some(v) }
        }
        let at = chrono::DateTime::from_timestamp(f[2].parse::<i64>().unwrap_or(0) / 1_000_000, 0)
            .map(|moment| moment.naive_utc())
            .unwrap_or_default();
        out.push(sumimi::service::uptime::UptimeCheck {
            status: if f[3] == "1" {
                sumimi::service::uptime::STATUS_UP
            } else {
                sumimi::service::uptime::STATUS_DOWN
            },
            http_code: empty(f[4]).and_then(|v| v.parse().ok()),
            latency_ms: empty(f[5]).and_then(|v| v.parse().ok()),
            error: empty(f[6]).map(|v| v.to_string()),
            network_ok: empty(f[7]).and_then(|v| v.parse().ok()),
            ..sumimi::service::uptime::UptimeCheck::new(f[0], Some(f[1].to_string()), at, ORG)
        });
    }
    out
}

/// **The hot layer, quantized** — two shapes:
///
/// - `level` — the latency as sixteen levels, `ok` and `network_ok` still
///   two columns;
/// - `one` — the flag and the level in **one byte** (the flag in the low
///   bits, the level above them).
fn sqlite_quant(csv: &Path) -> Result<()> {
    let dir = csv.parent().expect("a directory");
    let text = fs::read_to_string(csv)?;
    let mut rows = 0i64;
    let mut parsed: Vec<QuantRow> = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() != 8 {
            continue;
        }
        fn empty(v: &str) -> Option<&str> {
            if v.is_empty() { None } else { Some(v) }
        }
        parsed.push((
            f[0].to_string(), f[1].to_string(), f[2].parse::<i64>().unwrap() / 1_000_000,
            f[3].parse::<i64>().unwrap(),
            empty(f[4]).and_then(|v| v.parse::<i64>().ok()),
            empty(f[5]).and_then(|v| v.parse::<i64>().ok()),
            empty(f[6]).map(|v| v.to_string()),
            empty(f[7]).and_then(|v| v.parse::<i64>().ok()),
        ));
        rows += 1;
    }

    for shape in ["level", "one"] {
        let db = dir.join(format!("types_quant_{shape}.sqlite"));
        let _ = fs::remove_file(&db);
        let conn = rusqlite::Connection::open(&db)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let (ddl, sql) = if shape == "level" {
            (
                "CREATE TABLE uptime_target_check (
                    id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
                    ok INTEGER NOT NULL, status INTEGER, latency_level INTEGER, error TEXT, network_ok INTEGER);
                 CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
                "INSERT INTO uptime_target_check (target_id, url, at, ok, status, latency_level, error, network_ok)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
        } else {
            (
                "CREATE TABLE uptime_target_check (
                    id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
                    state INTEGER NOT NULL, status INTEGER, error TEXT);
                 CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
                "INSERT INTO uptime_target_check (target_id, url, at, state, status, error)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
        };
        conn.execute_batch(ddl)?;
        let started = Instant::now();
        let mut insert = conn.prepare(sql)?;
        for (target, url, at, ok, status, latency, error, network_ok) in &parsed {
            let level = latency.map(|v| match v {
                v if v < 5 => 0, v if v < 10 => 1, v if v < 20 => 2, v if v < 50 => 3,
                v if v < 100 => 4, v if v < 200 => 5, v if v < 500 => 6, v if v < 1000 => 7,
                v if v < 2000 => 8, v if v < 5000 => 9, v if v < 10000 => 10, v if v < 20000 => 11,
                v if v < 30000 => 12, v if v < 45000 => 13, v if v < 60000 => 14, _ => 15,
            });
            let flag = if *ok == 1 { 0 } else if *network_ok == Some(0) { 1 } else if status.is_none() { 2 } else { 3 };
            if shape == "level" {
                insert.execute(rusqlite::params![target, url, at, ok, status, level, error, network_ok])?;
            } else {
                // **One byte** — the flag in the low bits, the level above.
                let state = flag | level.map(|l| l << 2).unwrap_or(0);
                insert.execute(rusqlite::params![target, url, at, state, status, error])?;
            }
        }
        let insert = started.elapsed();
        conn.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;
        let file_bytes = fs::metadata(&db)?.len();
        println!("shape               {shape}");
        println!("file                {file_bytes} B ({:.1} B/row)", file_bytes as f64 / rows as f64);
        println!("insert              {:.3} s", insert.as_secs_f64());
    }
    Ok(())
}

/// **The hot layer's read** — the panel's two ways of asking:
///
/// - **the rows** — what the panel does today (`uptime_checks`): every
///   check of a target, newest first, at most ten thousand;
/// - **the counts** — the histogram of the levels: **sixteen rows out**,
///   whatever the target has.
///
/// And the third question: **what does a column that is there but never
/// written cost?** — that is what "turned off, but the column is still in
/// the table" pays. The shape with **no column at all** is the zero.
fn sqlite_count(dir: &str) -> Result<()> {
    let dir = Path::new(dir);
    let text = fs::read_to_string(dir.join("uptime.csv"))?;
    let target = text
        .lines()
        .nth(1)
        .expect("a row")
        .split(',')
        .next()
        .expect("the target id")
        .to_string();

    let level = "CASE
                  WHEN latency_ms IS NULL THEN NULL
                  WHEN latency_ms < 5 THEN 0
                  WHEN latency_ms < 10 THEN 1
                  WHEN latency_ms < 20 THEN 2
                  WHEN latency_ms < 50 THEN 3
                  WHEN latency_ms < 100 THEN 4
                  WHEN latency_ms < 200 THEN 5
                  WHEN latency_ms < 500 THEN 6
                  WHEN latency_ms < 1000 THEN 7
                  WHEN latency_ms < 2000 THEN 8
                  WHEN latency_ms < 5000 THEN 9
                  WHEN latency_ms < 10000 THEN 10
                  WHEN latency_ms < 20000 THEN 11
                  WHEN latency_ms < 30000 THEN 12
                  WHEN latency_ms < 45000 THEN 13
                  WHEN latency_ms < 60000 THEN 14
                  ELSE 15 END";

    // **The column that is there but never written** — the same table, the
    // same index, the level column always NULL.
    let nulls = dir.join("types_quant_null.sqlite");
    let _ = fs::remove_file(&nulls);
    {
        let conn = rusqlite::Connection::open(&nulls)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE uptime_target_check (
                id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
                ok INTEGER NOT NULL, status INTEGER, latency_level INTEGER, error TEXT, network_ok INTEGER);
             CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
        )?;
        let mut insert = conn.prepare(
            "INSERT INTO uptime_target_check (target_id, url, at, ok, status, latency_level, error, network_ok)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7)",
        )?;
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split(',').collect();
            if f.len() != 8 {
                continue;
            }
            fn empty(v: &str) -> Option<&str> {
                if v.is_empty() { None } else { Some(v) }
            }
            let at: i64 = f[2].parse()?;
            insert.execute(rusqlite::params![
                f[0], f[1], at / 1_000_000, f[3].parse::<i64>()?,
                empty(f[4]).map(|v| v.parse::<i64>()).transpose()?,
                empty(f[6]), empty(f[7]).map(|v| v.parse::<i64>()).transpose()?,
            ])?;
        }
        conn.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;
    }

    for (name, file, level_col) in [
        ("the exact shape", "types.sqlite", "latency_ms"),
        ("the level shape", "types_quant_level.sqlite", "latency_level"),
        ("the level shape, never written", "types_quant_null.sqlite", "latency_level"),
    ] {
        let path = dir.join(file);
        if !path.exists() {
            continue;
        }
        let conn = rusqlite::Connection::open(&path)?;
        let mut queries: Vec<(&str, String)> = vec![
            (
                "the rows (today's read)",
                format!(
                    "SELECT target_id, at, ok, status, {level_col}, error, network_ok, url
                     FROM uptime_target_check WHERE target_id = ?1 AND at >= 0
                     ORDER BY at DESC, id DESC LIMIT 10000"
                ),
            ),
            (
                "every row of the target",
                format!(
                    "SELECT target_id, at, ok, status, {level_col}, error, network_ok, url
                     FROM uptime_target_check WHERE target_id = ?1 AND at >= 0"
                ),
            ),
            (
                "the counts, the stored level",
                format!(
                    "SELECT {level_col}, COUNT(*) FROM uptime_target_check
                     WHERE target_id = ?1 AND at >= 0 GROUP BY 1"
                ),
            ),
            (
                "the chart: hour x level",
                format!(
                    "SELECT at / 3600, {level_col}, COUNT(*) FROM uptime_target_check
                     WHERE target_id = ?1 AND at >= 0 GROUP BY 1, 2"
                ),
            ),
        ];
        if level_col == "latency_ms" {
            queries.push((
                "the counts, computed",
                format!(
                    "SELECT {level} AS lvl, COUNT(*) FROM uptime_target_check
                     WHERE target_id = ?1 AND at >= 0 GROUP BY 1"
                ),
            ));
        }
        println!("shape               {name}");
        for (label, sql) in &queries {
            // **Five rounds, the median** — the machine is not quiet.
            let mut times = Vec::new();
            let mut out = 0i64;
            for _ in 0..5 {
                let started = Instant::now();
                let mut stmt = conn.prepare(sql)?;
                let mut rows = stmt.query([&target])?;
                let mut n = 0i64;
                while rows.next()?.is_some() {
                    n += 1;
                }
                times.push(started.elapsed().as_secs_f64() * 1000.0);
                out = n;
            }
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!("  {label:<34} {:>8.1} ms  ({out} rows out)", times[2]);
        }
    }
    Ok(())
}

/// **The point query** — the panel's read: **the last ten thousand checks
/// of one target**.
///
/// The hot layer answers it from an index (SQLite). DuckDB has no second
/// index, so the same question is a scan of the columnar file.
fn point_read(dir: &str) -> Result<()> {
    let dir = Path::new(dir);
    let text = fs::read_to_string(dir.join("uptime.csv"))?;
    let target = text
        .lines()
        .nth(1)
        .expect("a row")
        .split(',')
        .next()
        .expect("the target id")
        .to_string();
    let conn = Connection::open(dir.join("uptime.duckdb"))?;
    let queries: Vec<(&str, String)> = vec![
        (
            "the last 10,000 of one target",
            format!(
                "SELECT target_id, url, \"at\", ok, status, latency_ms, error, network_ok
                 FROM uptime_target_check WHERE target_id = '{target}'
                 ORDER BY \"at\" DESC LIMIT 10000"
            ),
        ),
        (
            "every check of one target",
            format!(
                "SELECT target_id, url, \"at\", ok, status, latency_ms, error, network_ok
                 FROM uptime_target_check WHERE target_id = '{target}'"
            ),
        ),
        (
            "the counts of one target",
            format!(
                "SELECT CASE
                            WHEN latency_ms IS NULL THEN NULL
                            WHEN latency_ms < 5 THEN 0
                            WHEN latency_ms < 10 THEN 1
                            WHEN latency_ms < 20 THEN 2
                            WHEN latency_ms < 50 THEN 3
                            WHEN latency_ms < 100 THEN 4
                            WHEN latency_ms < 200 THEN 5
                            WHEN latency_ms < 500 THEN 6
                            WHEN latency_ms < 1000 THEN 7
                            WHEN latency_ms < 2000 THEN 8
                            WHEN latency_ms < 5000 THEN 9
                            WHEN latency_ms < 10000 THEN 10
                            WHEN latency_ms < 20000 THEN 11
                            WHEN latency_ms < 30000 THEN 12
                            WHEN latency_ms < 45000 THEN 13
                            WHEN latency_ms < 60000 THEN 14
                            ELSE 15 END AS lvl, COUNT(*)
                 FROM uptime_target_check WHERE target_id = '{target}' GROUP BY 1"
            ),
        ),
    ];
    for (label, sql) in &queries {
        let mut times = Vec::new();
        let mut out = 0i64;
        for _ in 0..5 {
            let started = Instant::now();
            let mut stmt = conn.prepare(sql)?;
            let mut rows = stmt.query([])?;
            let mut n = 0i64;
            while rows.next()?.is_some() {
                n += 1;
            }
            times.push(started.elapsed().as_secs_f64() * 1000.0);
            out = n;
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("  {label:<34} {:>8.1} ms  ({out} rows out)", times[2]);
    }
    Ok(())
}

/// **Does the level column make the chart faster?** — the file has **both**
/// the exact latency and the level, and the three queries are timed:
///
/// - the histogram on the stored level;
/// - the same histogram computed from the exact latency;
/// - a filter on the level (the slow checks only) against a filter on the
///   exact latency.
fn chart(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let out = Path::new(dir).join("with_level.parquet");
    let _ = fs::remove_file(&out);
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms,
                CASE
                  WHEN latency_ms IS NULL THEN NULL
                  WHEN latency_ms < 5 THEN 0
                  WHEN latency_ms < 10 THEN 1
                  WHEN latency_ms < 20 THEN 2
                  WHEN latency_ms < 50 THEN 3
                  WHEN latency_ms < 100 THEN 4
                  WHEN latency_ms < 200 THEN 5
                  WHEN latency_ms < 500 THEN 6
                  WHEN latency_ms < 1000 THEN 7
                  WHEN latency_ms < 2000 THEN 8
                  WHEN latency_ms < 5000 THEN 9
                  WHEN latency_ms < 10000 THEN 10
                  WHEN latency_ms < 20000 THEN 11
                  WHEN latency_ms < 30000 THEN 12
                  WHEN latency_ms < 45000 THEN 13
                  WHEN latency_ms < 60000 THEN 14
                  ELSE 15 END AS latency_level,
                error, network_ok
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        out.display()
    ))?;
    let path = out.display().to_string();
    let level = "CASE
                  WHEN latency_ms IS NULL THEN NULL
                  WHEN latency_ms < 5 THEN 0
                  WHEN latency_ms < 10 THEN 1
                  WHEN latency_ms < 20 THEN 2
                  WHEN latency_ms < 50 THEN 3
                  WHEN latency_ms < 100 THEN 4
                  WHEN latency_ms < 200 THEN 5
                  WHEN latency_ms < 500 THEN 6
                  WHEN latency_ms < 1000 THEN 7
                  WHEN latency_ms < 2000 THEN 8
                  WHEN latency_ms < 5000 THEN 9
                  WHEN latency_ms < 10000 THEN 10
                  WHEN latency_ms < 20000 THEN 11
                  WHEN latency_ms < 30000 THEN 12
                  WHEN latency_ms < 45000 THEN 13
                  WHEN latency_ms < 60000 THEN 14
                  ELSE 15 END";
    // **The packed shape** — the level and the network bit in one column,
    // which is what reusing `network_ok` would mean.
    let packed = Path::new(dir).join("with_packed.parquet");
    let _ = fs::remove_file(&packed);
    conn.execute_batch(&format!(
        "COPY (SELECT target_id, url, \"at\", ok, status, latency_ms,
                ({level} | (CASE WHEN network_ok = 0 THEN 16 ELSE 0 END)) AS state,
                error
               FROM uptime_target_check ORDER BY \"at\")
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, COMPRESSION_LEVEL 19, PARQUET_VERSION 'v2', WRITE_BLOOM_FILTER false)",
        packed.display()
    ))?;
    let packed_path = packed.display().to_string();
    let queries = [
        ("histogram, the stored level", format!("SELECT latency_level, count(*) FROM read_parquet('{path}') GROUP BY 1")),
        ("histogram, computed", format!("SELECT {level} AS lvl, count(*) FROM read_parquet('{path}') GROUP BY 1")),
        ("histogram, the packed column", format!("SELECT (state & 15) AS lvl, count(*) FROM read_parquet('{packed_path}') GROUP BY 1")),
        ("filter, the stored level", format!("SELECT count(*) FROM read_parquet('{path}') WHERE latency_level >= 9")),
        ("filter, the exact value", format!("SELECT count(*) FROM read_parquet('{path}') WHERE latency_ms >= 5000")),
        ("filter, computed", format!("SELECT count(*) FROM read_parquet('{path}') WHERE ({level}) >= 9")),
        ("filter, the packed column", format!("SELECT count(*) FROM read_parquet('{packed_path}') WHERE (state & 15) >= 9")),
        ("network down, the packed bit", format!("SELECT count(*) FROM read_parquet('{packed_path}') WHERE (state & 16) = 16")),
    ];
    for (name, sql) in &queries {
        // **Five rounds, the median** — the machine is not quiet.
        let mut times = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let mut stmt = conn.prepare(sql)?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {}
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{name:<28} {:>8.1} ms (median of 5)", times[2]);
    }
    Ok(())
}

/// **The chart's queries, five times the rows** — the same comparison on
/// 4.97 million checks (ten targets' worth of a year), so the answer does
/// not rest on one million rows.
fn chart_scale(dir: &str) -> Result<()> {
    let source = Path::new(dir).join("uptime.duckdb");
    let conn = Connection::open(&source)?;
    let level = "CASE
                  WHEN latency_ms IS NULL THEN NULL
                  WHEN latency_ms < 5 THEN 0
                  WHEN latency_ms < 10 THEN 1
                  WHEN latency_ms < 20 THEN 2
                  WHEN latency_ms < 50 THEN 3
                  WHEN latency_ms < 100 THEN 4
                  WHEN latency_ms < 200 THEN 5
                  WHEN latency_ms < 500 THEN 6
                  WHEN latency_ms < 1000 THEN 7
                  WHEN latency_ms < 2000 THEN 8
                  WHEN latency_ms < 5000 THEN 9
                  WHEN latency_ms < 10000 THEN 10
                  WHEN latency_ms < 20000 THEN 11
                  WHEN latency_ms < 30000 THEN 12
                  WHEN latency_ms < 45000 THEN 13
                  WHEN latency_ms < 60000 THEN 14
                  ELSE 15 END";
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TABLE big AS
         WITH base AS (SELECT target_id, url, \"at\", ok, status, latency_ms, {level} AS latency_level, error, network_ok
                       FROM uptime_target_check)
         SELECT * FROM base
         UNION ALL SELECT * FROM base
         UNION ALL SELECT * FROM base
         UNION ALL SELECT * FROM base
         UNION ALL SELECT * FROM base",
        level = level
    ))?;
    let mut stmt = conn.prepare("SELECT count(*) FROM big")?;
    let rows: i64 = stmt.query_row([], |r| r.get(0))?;
    println!("rows                {rows}");
    for (name, sql) in [
        ("histogram, the stored level", "SELECT latency_level, count(*) FROM big GROUP BY 1"),
        ("histogram, computed", &format!("SELECT {level} AS lvl, count(*) FROM big GROUP BY 1", level = level)),
        ("filter, the stored level", "SELECT count(*) FROM big WHERE latency_level >= 9"),
        ("filter, computed", &format!("SELECT count(*) FROM big WHERE ({level}) >= 9", level = level)),
    ] {
        let mut times = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let mut stmt = conn.prepare(sql)?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {}
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{name:<28} {:>8.1} ms (median of 5)", times[2]);
    }
    Ok(())
}

/// **The hot layer** — the product's SQLite, as it is today.
///
/// The CSV's `at` is in microseconds (the generator's shape); the product's
/// column is in seconds. An empty latency is NULL, not an empty string.
fn sqlite(csv: &Path) -> Result<()> {
    let dir = csv.parent().expect("a directory");
    let db = dir.join("types.sqlite");
    let _ = fs::remove_file(&db);
    let conn = rusqlite::Connection::open(&db)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    // **The product's shape** (instance.rs).
    conn.execute_batch(
        "CREATE TABLE uptime_target_check (
            id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
            ok INTEGER NOT NULL, status INTEGER, latency_ms INTEGER, error TEXT, network_ok INTEGER);
         CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
    )?;

    // **The same rows without the latency column** — the difference is what
    // the column costs on disk.
    let without = dir.join("types_without.sqlite");
    let _ = fs::remove_file(&without);
    let other = rusqlite::Connection::open(&without)?;
    other.pragma_update(None, "journal_mode", "WAL")?;
    other.pragma_update(None, "synchronous", "NORMAL")?;
    other.execute_batch(
        "CREATE TABLE uptime_target_check (
            id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
            ok INTEGER NOT NULL, status INTEGER, error TEXT, network_ok INTEGER);
         CREATE INDEX uptime_target_check_at ON uptime_target_check (target_id, at);",
    )?;

    // **The table without the index** — the index is a cost of its own.
    let plain = dir.join("types_plain.sqlite");
    let _ = fs::remove_file(&plain);
    let bare = rusqlite::Connection::open(&plain)?;
    bare.pragma_update(None, "journal_mode", "WAL")?;
    bare.pragma_update(None, "synchronous", "NORMAL")?;
    bare.execute_batch(
        "CREATE TABLE uptime_target_check (
            id INTEGER PRIMARY KEY, target_id TEXT NOT NULL, url TEXT, at INTEGER NOT NULL,
            ok INTEGER NOT NULL, status INTEGER, latency_ms INTEGER, error TEXT, network_ok INTEGER);",
    )?;

    let started = Instant::now();
    let text = fs::read_to_string(csv)?;
    let mut insert = conn.prepare(
        "INSERT INTO uptime_target_check (target_id, url, at, ok, status, latency_ms, error, network_ok)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut insert_without = other.prepare(
        "INSERT INTO uptime_target_check (target_id, url, at, ok, status, error, network_ok)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut insert_bare = bare.prepare(
        "INSERT INTO uptime_target_check (target_id, url, at, ok, status, latency_ms, error, network_ok)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut rows = 0i64;
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() != 8 {
            continue;
        }
        fn empty(v: &str) -> Option<&str> {
            if v.is_empty() { None } else { Some(v) }
        }
        let at: i64 = f[2].parse()?;
        insert.execute(rusqlite::params![
            f[0], f[1], at / 1_000_000, f[3].parse::<i64>()?,
            empty(f[4]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[5]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[6]), empty(f[7]).map(|v| v.parse::<i64>()).transpose()?,
        ])?;
        insert_without.execute(rusqlite::params![
            f[0], f[1], at / 1_000_000, f[3].parse::<i64>()?,
            empty(f[4]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[6]), empty(f[7]).map(|v| v.parse::<i64>()).transpose()?,
        ])?;
        insert_bare.execute(rusqlite::params![
            f[0], f[1], at / 1_000_000, f[3].parse::<i64>()?,
            empty(f[4]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[5]).map(|v| v.parse::<i64>()).transpose()?,
            empty(f[6]), empty(f[7]).map(|v| v.parse::<i64>()).transpose()?,
        ])?;
        rows += 1;
    }
    let insert = started.elapsed();
    conn.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;
    other.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;
    bare.pragma_update(None, "wal_checkpoint", "TRUNCATE")?;

    let file_bytes = fs::metadata(&db)?.len();
    let without_bytes = fs::metadata(&without)?.len();
    let plain_bytes = fs::metadata(&plain)?.len();

    let started = Instant::now();
    let (count, sum) = conn.query_row(
        "SELECT count(*), sum(latency_ms) FROM uptime_target_check",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
    )?;
    let scan = started.elapsed();

    println!("rows                {count}");
    println!("file                {file_bytes} B ({:.1} B/row)", file_bytes as f64 / count as f64);
    println!("without latency     {without_bytes} B ⇒ the column costs {} B ({:.3} B/value)", file_bytes - without_bytes, (file_bytes - without_bytes) as f64 / count as f64);
    println!("without the index   {plain_bytes} B ⇒ the index costs {} B ({:.3} B/row)", file_bytes - plain_bytes, (file_bytes - plain_bytes) as f64 / count as f64);
    println!("insert              {:.3} s", insert.as_secs_f64());
    println!("scan                {:.3} s (sum {sum:?})", scan.as_secs_f64());
    let _ = rows;
    Ok(())
}
