//! **The field ids of a map column** —— 嵌套里的 key / value 有没有 id。
//!
//! The shards we write carry the field ids of the table's columns, because
//! Iceberg's readers map a file's columns to the table's columns **by id**.
//!
//! **A map is a nested column** — the Parquet file holds it as a group
//! (`key_value`) with a `key` and a `value` under it ⇒ ⇒ so the question is
//! whether the ids reach **inside** the group, and what the Iceberg table's
//! schema has to declare for them to agree.
//!
//! ```bash
//! cargo run --release --example props_fieldids -p sumimi-service
//! ```

use duckdb::Connection;

fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join("sumimi-props-fieldids");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("shard.parquet");

    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb version: {version}");

    // The real table — the real columns, and the map columns with the map
    // types the product uses.
    let ddl = sumimi::service::schema::columns_ddl(sumimi::service::schema::EVENT, &Duck);
    conn.execute_batch(&format!("CREATE TABLE website_event ({ddl});"))?;

    conn.execute_batch(
        "INSERT INTO website_event \
         (event_id, website_id, visit_id, session_id, created_at, \
          props_string, props_number, props_date, has_props) \
         VALUES \
         ('11111111-1111-1111-1111-111111111111', 'site-1', \
          '33333333-3333-3333-3333-333333333333', '\\x0102030405060708'::BLOB, \
          TIMESTAMP '2026-12-01 00:00:00', \
          MAP {'plan': 'pro'}, MAP {'seats': 3}, MAP {'when': TIMESTAMP '2026-12-02 03:04:05'}, TRUE), \
         ('22222222-2222-2222-2222-222222222222', 'site-1', \
          '44444444-4444-4444-4444-444444444444', '\\x0102030405060708'::BLOB, \
          TIMESTAMP '2026-12-01 00:01:00', \
          NULL, NULL, NULL, FALSE);",
    )?;

    // The ids of the top-level columns — the same map the cold tier writes.
    let ids = sumimi::service::schema::EVENT
        .iter()
        .enumerate()
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect::<Vec<_>>()
        .join(", ");

    // **The nested paths** — DuckDB's `FIELD_IDS` takes a struct, so a dotted
    // name is a **path**, not a second id.
    let nested_only: Vec<String> = sumimi::service::schema::EVENT
        .iter()
        .enumerate()
        .filter(|(_, column)| !column.name.starts_with("props_"))
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect();
    let nested_only = format!(
        "{}, \"{}.key\": 1001, \"{}.value\": 1002",
        nested_only.join(", "),
        sumimi::service::props::STRING,
        sumimi::service::props::STRING,
    );

    // **The top-level ids alone** — the map the cold tier writes today.
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM website_event ORDER BY created_at) \
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{ids}}})",
        file.to_string_lossy().replace('\'', "''"),
    ))?;

    // **The nested paths alone** — the leaf's own id is left out.
    let nested_file = dir.join("shard-nested.parquet");
    match conn.execute_batch(&format!(
        "COPY (SELECT * FROM website_event ORDER BY created_at) \
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{nested_only}}})",
        nested_file.to_string_lossy().replace('\'', "''"),
    )) {
        Ok(()) => {
            println!("\n=== the nested paths alone: accepted ===");
            let mut stmt = conn.prepare(
                "SELECT name, field_id FROM parquet_schema(?) \
                 WHERE name IN ('props_string', 'key', 'value', 'key_value') \
                 ORDER BY name",
            )?;
            let mut rows = stmt.query([nested_file.to_string_lossy().to_string()])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                let id: Option<i64> = row.get(1)?;
                println!("{name:20} id={id:?}");
            }
        }
        Err(e) => println!("\n=== the nested paths alone: refused ===\n{e}"),
    }

    println!("\n=== the file's schema (what the reader sees) ===");
    let mut stmt = conn.prepare(
        "SELECT name, type, field_id \
         FROM parquet_schema(?) ORDER BY file_name, name",
    )?;
    let mut rows = stmt.query([file.to_string_lossy().to_string()])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let kind: Option<String> = row.get(1)?;
        let id: Option<i64> = row.get(2)?;
        println!("{name:40} {:30} id={id:?}", kind.unwrap_or_default());
    }
    drop(rows);
    drop(stmt);

    println!("\n=== the rows come back ===");
    let mut stmt = conn.prepare(
        "SELECT event_id, props_string['plan'], props_number['seats'], props_date['when'], has_props \
         FROM read_parquet(?) ORDER BY created_at",
    )?;
    let mut rows = stmt.query([file.to_string_lossy().to_string()])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let string: Option<String> = row.get(1)?;
        let number: Option<f64> = row.get(2)?;
        let date: Option<String> = row.get(3)?;
        let flag: Option<bool> = row.get(4)?;
        println!("{id}  string={string:?} number={number:?} date={date:?} flag={flag:?}");
    }

    println!("\nfile: {}", file.display());
    Ok(())
}

/// How DuckDB spells the kinds.
struct Duck;

impl sumimi::service::schema::Types for Duck {
    fn row_id(&self) -> String {
        "BIGINT NOT NULL".to_string()
    }
    fn text(&self) -> String {
        "VARCHAR".to_string()
    }
    fn blob(&self) -> String {
        "BLOB".to_string()
    }
    fn uuid(&self) -> String {
        "UUID".to_string()
    }
    fn event_id(&self) -> String {
        "UUID".to_string()
    }
    fn int(&self) -> String {
        "BIGINT".to_string()
    }
    fn small(&self) -> String {
        "INTEGER".to_string()
    }
    fn real(&self) -> String {
        "DOUBLE".to_string()
    }
    fn time(&self) -> String {
        "TIMESTAMP".to_string()
    }
    fn time_nano(&self) -> String {
        "TIMESTAMP_NS".to_string()
    }
    fn bool(&self) -> String {
        "BOOLEAN".to_string()
    }
    fn map(&self, value: sumimi::service::schema::MapValue) -> String {
        match value {
            sumimi::service::schema::MapValue::Text => "MAP(VARCHAR, VARCHAR)".to_string(),
            sumimi::service::schema::MapValue::Real => "MAP(VARCHAR, DOUBLE)".to_string(),
            sumimi::service::schema::MapValue::Time => "MAP(VARCHAR, TIMESTAMP)".to_string(),
        }
    }
}
