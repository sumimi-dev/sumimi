//! **Can our write path write a map column?** — the DuckDB crate's answer.
//!
//! The proposal (mneme#227) puts the properties in the event row, as three map
//! columns. So the question is whether the row-append path can bind a map
//! value — the crate has `Value::Map`, and `Value` is a `ToSql`, but the
//! binding of a container is its own code path (`bind_container.rs`).
//!
//! Three ways to write a map, and what each one does:
//!
//! 1. **the appender** (`append_row`) with a `Value::Map` — our write path;
//! 2. the appender with a **JSON text** and a cast in the statement;
//! 3. the appender with a **struct** and a cast in the statement.
//!
//! ```bash
//! cargo run --release --example props_map_write -p sumimi-service
//! ```

use duckdb::types::Value;
use duckdb::Connection;

fn main() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb version: {version}");

    conn.execute_batch(
        "CREATE TABLE t (id BIGINT, props_num MAP(VARCHAR, DOUBLE), props_str MAP(VARCHAR, VARCHAR));",
    )?;

    // 1. The appender with a `Value::Map`.
    {
        let mut appender = conn.appender("t")?;
        let map = duckdb::types::OrderedMap::from(vec![
            (Value::Text("price".to_string()), Value::Double(9.5)),
            (Value::Text("qty".to_string()), Value::Double(3.0)),
        ]);
        let str_map = duckdb::types::OrderedMap::from(vec![(
            Value::Text("sku".to_string()),
            Value::Text("sku-1".to_string()),
        )]);
        let num_value = Value::Map(map);
        let str_value = Value::Map(str_map);
        let row: Vec<&dyn duckdb::types::ToSql> = vec![&1i64, &num_value, &str_value];
        match appender.append_row(row.as_slice()) {
            Ok(()) => println!("1. the appender with a Value::Map: wrote it"),
            Err(error) => println!("1. the appender with a Value::Map: FAILED — {error}"),
        }
    }

    // 2. The appender with a JSON text, cast in the statement.
    {
        let mut appender = conn.appender("t")?;
        let row: Vec<&dyn duckdb::types::ToSql> = vec![
            &2i64,
            &"{\"price\": 12.0}",
            &"{\"sku\": \"sku-2\"}",
        ];
        match appender.append_row(row.as_slice()) {
            Ok(()) => println!("2. the appender with a JSON text: wrote it"),
            Err(error) => println!("2. the appender with a JSON text: FAILED — {error}"),
        }
    }

    // What is in the table?
    let mut stmt = conn.prepare("SELECT id, props_num, props_str FROM t ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        // A typed getter on a map column: does the crate have one?
        let typed = row
            .get::<_, String>(1)
            .unwrap_or_else(|e| format!("(no typed getter: {e})"));
        let as_value = row.get::<_, Value>(1).map(|v| format!("{v:?}")).unwrap_or_else(|e| format!("(no value: {e})"));
        Ok(format!("{} | {typed} | {as_value}", row.get::<_, i64>(0)?))
    })?;
    for row in rows {
        println!("   {}", row?);
    }

    // And the filter a customer would write.
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM t WHERE props_num['price'] < 10",
        [],
        |row| row.get(0),
    )?;
    println!("the rows with props_num['price'] < 10: {count}");
    Ok(())
}
