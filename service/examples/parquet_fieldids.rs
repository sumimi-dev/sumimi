//! Do the Parquet shards need **field ids** to live in an Iceberg table — and what does it cost?
//!
//! Iceberg's data files carry the field ids of the table's columns in the
//! Parquet footer (`PARQUET:field_id`), and a reader maps the file's columns
//! to the table's columns by id. A reader that finds no ids has nothing to
//! map by: the DuckDB Iceberg extension read such a file as *rows with every
//! column null*, silently.
//!
//! So the shards we write have to carry the ids. Three questions:
//!
//! 1. **Does DuckDB write them?** (the default `COPY ... TO`)
//! 2. **Can DuckDB write them?** (the `FIELD_IDS` copy option)
//! 3. **What does it cost?** (bytes on the disk)
//!
//! The columns are the real ones (`website_event`), so the byte count is the
//! one a real shard pays.
//!
//! ```bash
//! cargo run --release --example parquet_fieldids -p sumimi-service
//! ```

use duckdb::Connection;

/// How many rows to write.
fn rows() -> usize {
    std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(100_000)
}

/// The columns of `website_event`, in the table's order.
fn event_columns(conn: &Connection) -> anyhow::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info('website_event')")?;
    let mut rows = stmt.query([])?;
    let mut columns = Vec::new();
    while let Some(row) = rows.next()? {
        columns.push(row.get::<_, String>(0)?);
    }
    Ok(columns)
}

fn main() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb version: {version}");

    // **A file to look into** — `cargo run --release --example parquet_fieldids
    // -p sumimi-service -- <file.parquet>` prints how its bytes are spent.
    if let Some(path) = std::env::args().nth(1) {
        if path.ends_with(".parquet") {
            let size = std::fs::metadata(&path)?.len();
            println!("file: {path}\n  on disk: {size} bytes");
            let mut stmt = conn.prepare("DESCRIBE SELECT * FROM parquet_metadata(?1)")?;
            let columns: Vec<String> = stmt
                .query_map([&path], |row| row.get::<_, String>(0))?
                .filter_map(|row| row.ok())
                .collect();
            println!("  parquet_metadata columns: {}", columns.join(", "));
            match conn.query_row(
                "SELECT sum(total_compressed_size), sum(total_uncompressed_size) \
                 FROM parquet_metadata(?1)",
                [&path],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            ) {
                Ok((compressed, uncompressed)) => println!(
                    "  the data pages (compressed): {compressed} bytes\n  \
                     the rows, uncompressed: {uncompressed} bytes\n  \
                     the footer and the page headers: {} bytes",
                    size as i64 - compressed
                ),
                Err(e) => println!("  the sizes could not be read: {e}"),
            }
            return Ok(());
        }
    }

    // The real schema — for the column names and their count.
    conn.execute_batch(&format!(
        "CREATE TABLE website_event ({});",
        sumimi_service::db::event_columns_ddl()
    ))?;
    let columns = event_columns(&conn)?;
    println!("columns: {}", columns.len());

    // The same column names, one simple type each: the footer cost of the
    // ids is per column, so the widths do not matter for the byte count.
    let ddl = columns
        .iter()
        .map(|c| format!("{c} DOUBLE"))
        .collect::<Vec<_>>()
        .join(", ");
    conn.execute_batch(&format!("CREATE TABLE probe ({ddl});"))?;
    let values = columns
        .iter()
        .map(|_| "i::DOUBLE")
        .collect::<Vec<_>>()
        .join(", ");
    conn.execute_batch(&format!(
        "INSERT INTO probe SELECT {values} FROM range({}) t(i);",
        rows()
    ))?;

    // The ids: one per column, in the table's order. That is the same map the
    // Iceberg table's schema declares (1..N in the table's column order).
    let ids = columns
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\": {}", i + 1))
        .collect::<Vec<_>>()
        .join(", ");

    for (name, options) in [
        ("plain", String::new()),
        ("with_field_ids", format!(", FIELD_IDS {{{ids}}}")),
    ] {
        let path = format!("/tmp/parquet_fieldids_{name}.parquet");
        let _ = std::fs::remove_file(&path);
        let copy = format!("COPY probe TO '{path}' (FORMAT PARQUET{options})");
        match conn.execute_batch(&copy) {
            Ok(()) => {
                let size = std::fs::metadata(&path)?.len();
                let mut stmt = conn.prepare(&format!(
                    "SELECT name, field_id FROM parquet_schema('{path}') WHERE field_id IS NOT NULL"
                ))?;
                let mut rows = stmt.query([])?;
                let mut with_ids = Vec::new();
                while let Some(row) = rows.next()? {
                    with_ids.push(format!("{}={}", row.get::<_, String>(0)?, row.get::<_, i64>(1)?));
                }
                println!(
                    "{name:16} {size:>12} bytes | columns with a field id: {} | {}",
                    with_ids.len(),
                    if with_ids.is_empty() {
                        "none".to_string()
                    } else {
                        format!("{} ... {}", with_ids[0], with_ids[with_ids.len() - 1])
                    }
                );
            }
            Err(e) => println!("{name:16} FAILED: {e}"),
        }
    }

    Ok(())
}
