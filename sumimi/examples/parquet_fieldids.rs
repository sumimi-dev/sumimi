//! **Parquet 的字段 id** —— Iceberg 要的那一串数字，用真实的表量。
//!
//! Iceberg's data files carry the field ids of the table's columns in the
//! Parquet footer (`PARQUET:field_id`); a reader maps the file's columns to
//! the table's columns by id. **A file without them is not "unreadable" — it is
//! read as empty** (the DuckDB Iceberg extension returns the rows with every
//! column null, silently).
//!
//! So the shards we write have to carry them. Three questions, measured on
//! the **real** table (the product's `website_event`, 51 columns):
//!
//! 1. **Does the default `COPY` write them?** (no)
//! 2. **Can DuckDB write them?** (yes — the `FIELD_IDS` copy option)
//! 3. **What does it cost?** (bytes on the disk)
//!
//! It also writes a small **JSON sidecar** — the columns with their ids and
//! their Iceberg types — because that is exactly the map the Iceberg table's
//! schema has to declare, and the two must be the same map.
//!
//! ```bash
//! cargo run --release --example parquet_fieldids -p sumimi-service
//! ```

use std::collections::HashMap;

use duckdb::Connection;

/// The column list of `website_event` — the real one.
fn columns() -> &'static [sumimi::service::schema::Column] {
    sumimi::service::schema::EVENT
}

fn main() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb version: {version}");

    // The real table — the real columns, the real types (the ids are UUIDs).
    conn.execute_batch(&format!(
        "CREATE TABLE website_event ({});",
        sumimi::service::db::event_columns_ddl()
    ))?;
    conn.execute_batch(
        "INSERT INTO website_event \
         (event_id, website_id, visit_id, session_id, session_start, created_at, url_path, referrer_domain) \
         SELECT uuid(), 'site-1', uuid(), '\\x0011223344556677'::BLOB, \
                TIMESTAMP '2026-11-30 12:00:00', TIMESTAMP '2026-11-30 12:00:01', \
                '/p', 'example.com' \
         FROM range(3);",
    )?;
    let rows: i64 = conn.query_row("SELECT count(*) FROM website_event", [], |row| row.get(0))?;
    println!("the rows: {rows}");

    // The ids: one per column, in the table's order.
    let columns = columns();
    let ids = columns
        .iter()
        .enumerate()
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect::<Vec<_>>()
        .join(", ");
    println!("the columns: {}", columns.len());

    // The two writes: plain, and with the ids.
    let mut sizes = HashMap::new();
    for (label, options) in [
        ("plain", String::new()),
        ("with_field_ids", format!(", FIELD_IDS {{{ids}}}")),
    ] {
        let path = format!("/tmp/parquet_fieldids_{label}.parquet");
        let _ = std::fs::remove_file(&path);
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM website_event) TO '{path}' (FORMAT PARQUET, COMPRESSION ZSTD{options})"
        ))?;
        let size = std::fs::metadata(&path)?.len();

        // How many columns carry an id?
        let mut stmt = conn.prepare(&format!(
            "SELECT count(*) FROM parquet_schema('{path}') WHERE field_id IS NOT NULL"
        ))?;
        let with_ids: i64 = stmt.query_row([], |row| row.get(0))?;

        // And the ids themselves, for the first few.
        let mut stmt = conn.prepare(&format!(
            "SELECT name, field_id FROM parquet_schema('{path}') \
             WHERE field_id IS NOT NULL ORDER BY field_id LIMIT 3"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(format!(
                "{}={}",
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?
            ))
        })?;
        let mut sample = Vec::new();
        for row in rows {
            sample.push(row?);
        }

        println!(
            "{label:16} {size:>12} bytes | the columns with an id: {with_ids}/{} | {}",
            columns.len(),
            sample.join(", ")
        );
        sizes.insert(label.to_string(), size);
    }

    // The sidecar: the columns with their ids and their Iceberg types — the
    // map the Iceberg table's schema has to declare, and the same map the
    // `FIELD_IDS` option wrote.
    //
    // **The schema is the cold tier's own** (see `crate::cold::iceberg_schema`)
    // — the map columns bring their **nested** ids with them (the key and the
    // value of a map), which the file cannot carry (DuckDB's `FIELD_IDS` is a
    // flat map of column names).
    let schema = sumimi::service::cold::iceberg_schema("website_event")
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let sidecar = format!(
        "{{\"file\": \"/tmp/parquet_fieldids_with_field_ids.parquet\", \"rows\": {rows}, \"columns\": [{schema}]}}"
    );
    std::fs::write("/tmp/parquet_fieldids_schema.json", &sidecar)?;
    println!("the schema sidecar: /tmp/parquet_fieldids_schema.json");

    Ok(())
}
