//! **The two shapes of the properties, measured on the disk.**
//!
//! The proposal (mneme#227) says: drop the EAV table, put the properties back
//! into the event row as three map columns — one per value type. It claims the
//! disk shrinks by 40–70% against EAV. **That number is a guess until it is
//! measured**, so this measures it.
//!
//! Three databases, the **same** events in each (the generator is
//! deterministic, so the event rows are byte for byte the same):
//!
//! | file | the event table | the properties |
//! |---|---|---|
//! | `props_base.duckdb` | the real `website_event` (51 columns) | none |
//! | `props_eav.duckdb` | the real `website_event` (51 columns) | the real `website_event_data` (11 columns, EAV) |
//! | `props_merged.duckdb` | the real `website_event` + three map columns | in the row |
//!
//! The property part is then `size(with properties) - size(without)`, and the
//! two shapes are compared on that.
//!
//! **The scale is a million events** — the default, not a stress test. The
//! properties: **24% of the events have some** (the share the real traffic
//! has), and those events carry 2.8 properties each (four slots, with the
//! shares of the real traffic).
//!
//! ```bash
//! cargo run --release --example props_shape_bytes -p sumimi-service
//! ```

use std::path::Path;

use duckdb::Connection;

/// How many events — the environment can raise it (`PROPS_EVENTS`).
fn events() -> i64 {
    std::env::var("PROPS_EVENTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000)
}

/// The prefix of the file names (`PROPS_PREFIX`) — so a bigger run does not
/// overwrite the smaller one.
fn prefix() -> String {
    std::env::var("PROPS_PREFIX").unwrap_or_else(|_| "props".to_string())
}

/// The property slots — the key, the type, and the share of the events that
/// carry it (out of the 24% that have any property at all).
const SLOTS: [(i64, &str); 4] = [(100, "price"), (5, "sku"), (5, "qty"), (5, "order_date")];

/// **Clustered** (`PROPS_CLUSTER=1`): the properties sit in one block of rows
/// instead of being spread over all of them.
///
/// The flag `has_props` is supposed to let the engine skip the row groups
/// that hold no properties — but that only works if the properties are
/// **clustered**: spread out, every row group has some.
fn clustered() -> bool {
    std::env::var("PROPS_CLUSTER").is_ok()
}

/// **NULL instead of an empty map** (`PROPS_NULL=1`): the map columns are NULL
/// where the type has nothing — the validity mask instead of a container.
fn null_maps() -> bool {
    std::env::var("PROPS_NULL").is_ok()
}

/// The six columns of the parallel-array shape (`PROPS_SHAPE=arrays`).
///
/// The keys and the values are **two parallel lists**: `string_keys` with
/// `string_values`, `number_keys` with `number_values`, `date_keys` with
/// `date_values`.
fn arrays_shape() -> bool {
    std::env::var("PROPS_SHAPE").as_deref() == Ok("arrays")
}

/// The name of a file, and its path.
fn path_of(name: &str) -> String {
    format!("/tmp/{}_{name}.duckdb", prefix())
}

/// **A value for one column of the event table**, given the row number `g`.
///
/// The values vary the way traffic varies: the paths repeat (fifty of them),
/// the regions repeat (thirty), the ids are all different. A column that
/// never repeats would measure the dictionary, not the shape.
fn value_for(column: &sumimi::service::schema::Column, g: &str) -> String {
    use sumimi::service::schema::Kind;
    match column.kind {
        Kind::RowId => format!("({g})::BIGINT"),
        Kind::EventId => format!("md5('e' || ({g})::VARCHAR)::UUID"),
        Kind::Uuid => format!("md5('v' || ({g})::VARCHAR)::UUID"),
        Kind::Blob => {
            format!("('\\x' || lpad(to_hex(({g}) % 18446744073709551615), 16, '0'))::BLOB")
        }
        Kind::Text => format!("'{}-' || (({g}) % 50)", column.name),
        Kind::Int => format!("(({g}) % 1000)::BIGINT"),
        Kind::Small => format!("((({g}) % 7))::INTEGER"),
        Kind::Real => format!("((({g}) % 10000) / 100.0)::DOUBLE"),
        Kind::Time => format!("TIMESTAMP '2026-12-01 00:00:00' + INTERVAL (({g})) SECOND"),
        Kind::TimeNano => format!("make_timestamp_ns((({g}) % 1000000) * 1000000000)"),
        Kind::Bool => "TRUE".to_string(),
        // **The map columns are written by the shape's own insert** — the
        // values here are the columns that are not maps.
        Kind::Map(_) => "NULL".to_string(),
    }
}

/// **The insert of the event table** — the real schema, a million rows.
fn insert_events(conn: &Connection) -> anyhow::Result<()> {
    let columns = sumimi::service::schema::EVENT;
    let names = columns
        .iter()
        .map(|column| column.name.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let values = columns
        .iter()
        .map(|column| value_for(column, "g"))
        .collect::<Vec<_>>()
        .join(", ");
    conn.execute_batch(&format!(
        "INSERT INTO website_event ({names}) SELECT {values} FROM range({events}) t(g);",
        events = events(),
    ))?;
    Ok(())
}

/// **The condition under which an event carries a property** — the first slot
/// is every event that has any property (24% of them), the others are shares
/// of that.
fn slot_condition(index: usize) -> String {
    if clustered() {
        // The same counts, in one block at the front.
        let share = match index {
            0 => 24,
            1 => 20,
            2 => 15,
            _ => 10,
        };
        return format!("g < {}", events() * share / 100);
    }
    match index {
        0 => "g % 100 < 24".to_string(),
        1 => "g % 100 < 24 AND g % 5 < 4".to_string(),
        2 => "g % 100 < 24 AND g % 5 < 3".to_string(),
        _ => "g % 100 < 24 AND g % 5 < 2".to_string(),
    }
}

/// **The value of one property** — by key.
fn slot_value(key: &str, g: &str) -> String {
    match key {
        "price" => format!("((({g}) % 1000) / 10.0)::DOUBLE"),
        "qty" => format!("((({g}) % 7))::DOUBLE"),
        "sku" => format!("'sku-' || (({g}) % 50)"),
        _ => format!(
            "(TIMESTAMP '2026-12-01 00:00:00' + INTERVAL (({g}) % 86400) SECOND)::TIMESTAMP"
        ),
    }
}

/// **The EAV property rows** — one row per property, with the six columns of
/// context the table carries.
fn insert_property_rows(conn: &Connection) -> anyhow::Result<()> {
    let context = "md5('e' || (g)::VARCHAR)::UUID, 'site-1', \
                    ('\\x' || lpad(to_hex((g) % 18446744073709551615), 16, '0'))::BLOB, \
                    'url_path-' || (g % 50), 'event_name-' || (g % 50), \
                    TIMESTAMP '2026-12-01 00:00:00' + INTERVAL (g) SECOND";
    for (index, (_, key)) in SLOTS.iter().enumerate() {
        let value = slot_value(key, "g");
        // The value goes into the column its type belongs to; the other two
        // stay null — the same three columns the table has today.
        let (string_value, number_value, date_value, data_type) = match *key {
            "price" | "qty" => ("NULL".to_string(), value, "NULL".to_string(), "'number'"),
            "sku" => (value, "NULL".to_string(), "NULL".to_string(), "'string'"),
            _ => (
                "NULL".to_string(),
                "NULL".to_string(),
                value,
                "'date'",
            ),
        };
        conn.execute_batch(&format!(
            "INSERT INTO website_event_data \
             (event_id, website_id, session_id, url_path, event_name, created_at, \
              data_key, string_value, number_value, date_value, data_type) \
             SELECT {context}, '{key}', {string_value}, {number_value}, {date_value}, {data_type} \
             FROM range({events}) t(g) WHERE {condition};",
            condition = slot_condition(index),
            events = events(),
        ))?;
    }
    Ok(())
}

/// **The three map columns** — the same properties, in the row.
///
/// The maps are built from the same conditions as the EAV rows, so the two
/// shapes hold the same data. Each map is built from one list of entries, so
/// the value types stay the ones the column declares.
/// The map column: the map itself, or NULL when the type has nothing.
///
/// The numeric map holds the price and the quantity, so its condition is
/// either of the two.
fn column_of(entry: String, kind: &str, slot: usize) -> String {
    let map = format!("map_from_entries({entry})::MAP(VARCHAR, {kind})");
    if !null_maps() {
        return map;
    }
    let condition = match slot {
        1 => slot_condition(1),
        2 => format!("({} OR {})", slot_condition(0), slot_condition(2)),
        _ => slot_condition(3),
    };
    format!("CASE WHEN {condition} THEN {map} ELSE NULL END")
}

fn insert_maps(conn: &Connection) -> anyhow::Result<()> {
    // The numeric map: the price and the quantity, when the event has them.
    let numeric = |key: &str| {
        format!(
            "CASE WHEN {condition} THEN [{{'key': '{key}', 'value': {value}}}] ELSE [] END",
            condition = slot_condition(SLOTS.iter().position(|(_, k)| *k == key).unwrap()),
            value = slot_value(key, "g"),
        )
    };
    let names = sumimi::service::schema::EVENT
        .iter()
        .map(|column| column.name.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let values = sumimi::service::schema::EVENT
        .iter()
        .map(|column| value_for(column, "g"))
        .collect::<Vec<_>>()
        .join(", ");
    if arrays_shape() {
        // The six parallel lists: the keys and the values, side by side.
        let string_keys = format!(
            "CASE WHEN {sku} THEN ['sku'] ELSE []::VARCHAR[] END",
            sku = slot_condition(1)
        );
        let string_values = format!(
            "CASE WHEN {sku} THEN [{value}] ELSE []::VARCHAR[] END",
            sku = slot_condition(1),
            value = slot_value("sku", "g")
        );
        let number_keys = format!(
            "list_concat(CASE WHEN {price} THEN ['price'] ELSE []::VARCHAR[] END, \
                           CASE WHEN {qty} THEN ['qty'] ELSE []::VARCHAR[] END)",
            price = slot_condition(0),
            qty = slot_condition(2)
        );
        let number_values = format!(
            "list_concat(CASE WHEN {price} THEN [{price_value}] ELSE []::DOUBLE[] END, \
                           CASE WHEN {qty} THEN [{qty_value}] ELSE []::DOUBLE[] END)",
            price = slot_condition(0),
            qty = slot_condition(2),
            price_value = slot_value("price", "g"),
            qty_value = slot_value("qty", "g")
        );
        let date_keys = format!(
            "CASE WHEN {date} THEN ['order_date'] ELSE []::VARCHAR[] END",
            date = slot_condition(3)
        );
        let date_values = format!(
            "CASE WHEN {date} THEN [{value}] ELSE []::TIMESTAMP[] END",
            date = slot_condition(3),
            value = slot_value("order_date", "g")
        );
        conn.execute_batch(&format!(
            "INSERT INTO website_event ({names}, string_keys, string_values, \
             number_keys, number_values, date_keys, date_values, has_props) \
             SELECT {values}, {string_keys}, {string_values}, {number_keys}, \
                    {number_values}, {date_keys}, {date_values}, ({condition}) \
             FROM range({events}) t(g);",
            names = names,
            values = values,
            events = events(),
            string_keys = string_keys,
            string_values = string_values,
            number_keys = number_keys,
            number_values = number_values,
            date_keys = date_keys,
            date_values = date_values,
            condition = slot_condition(0),
        ))?;
        return Ok(());
    }
    conn.execute_batch(&format!(
        "INSERT INTO website_event ({names}, props_string, props_number, props_date, has_props) \
         SELECT {values}, \
                {sku_column}, \
                {number_column}, \
                {date_column}, \
                ({condition}) \
         FROM range({events}) t(g);",
        events = events(),
        condition = slot_condition(0),
        sku_column = column_of(numeric("sku"), "VARCHAR", 1),
        number_column = column_of(
            format!(
                "list_concat({}, {})",
                numeric("price"),
                numeric("qty")
            ),
            "DOUBLE",
            2,
        ),
        date_column = column_of(numeric("order_date"), "TIMESTAMP", 3),
    ))?;
    Ok(())
}

/// The size of a database file, after the checkpoint.
fn size_of(path: &str) -> u64 {
    std::fs::metadata(Path::new(path)).map(|meta| meta.len()).unwrap_or(0)
}

/// **The same data in Parquet** — the cold layer's format, and a format with
/// no slack: every column has its own pages, so the bytes add up.
///
/// The DuckDB file is not a fair measure: each column's last block is only
/// partly used, so a few megabytes of map data can hide in the slack of the
/// fifty-one event columns. Parquet has no such slack.
fn parquet_of(conn: &Connection, name: &str, query: &str) -> anyhow::Result<(u64, Vec<(String, u64)>)> {
    let path = format!("/tmp/{}_{name}.parquet", prefix());
    let _ = std::fs::remove_file(&path);
    conn.execute_batch(&format!(
        "COPY ({query}) TO '{path}' (FORMAT PARQUET, COMPRESSION ZSTD)"
    ))?;
    let size = std::fs::metadata(Path::new(&path))?.len();

    // The bytes per column, out of the file's own metadata.
    let mut stmt = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size) \
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY 1",
    )?;
    let rows = stmt.query_map([path.as_str()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
    })?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row?);
    }
    Ok((size, columns))
}

/// Build one database: the events, and (maybe) the properties.
fn build(name: &str, merged: bool, eav: bool) -> anyhow::Result<(i64, i64)> {
    let path = path_of(name);
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path)?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("{name}: duckdb {version}");

    let mut ddl = format!(
        "CREATE TABLE website_event ({});",
        sumimi::service::db::event_columns_ddl()
    );
    if merged {
        if arrays_shape() {
            ddl.push_str(
                "ALTER TABLE website_event ADD COLUMN string_keys VARCHAR[];\
                 ALTER TABLE website_event ADD COLUMN string_values VARCHAR[];\
                 ALTER TABLE website_event ADD COLUMN number_keys VARCHAR[];\
                 ALTER TABLE website_event ADD COLUMN number_values DOUBLE[];\
                 ALTER TABLE website_event ADD COLUMN date_keys VARCHAR[];\
                 ALTER TABLE website_event ADD COLUMN date_values TIMESTAMP[];\
                 ALTER TABLE website_event ADD COLUMN has_props BOOLEAN;",
            );
        } else {
            ddl.push_str(
                "ALTER TABLE website_event ADD COLUMN props_string MAP(VARCHAR, VARCHAR);\
                 ALTER TABLE website_event ADD COLUMN props_number MAP(VARCHAR, DOUBLE);\
                 ALTER TABLE website_event ADD COLUMN props_date MAP(VARCHAR, TIMESTAMP);\
                 ALTER TABLE website_event ADD COLUMN has_props BOOLEAN;",
            );
        }
    }
    conn.execute_batch(&ddl)?;

    if merged {
        insert_maps(&conn)?;
    } else {
        insert_events(&conn)?;
        if eav {
            conn.execute_batch(&format!(
                "CREATE TABLE website_event_data ({});",
                sumimi::service::schema::columns_ddl(
                    sumimi::service::schema::EVENT_DATA,
                    &sumimi::service::db::Duck,
                )
            ))?;
            insert_property_rows(&conn)?;
        }
    }

    let events: i64 = conn.query_row("SELECT count(*) FROM website_event", [], |row| row.get(0))?;
    let properties: i64 = if eav {
        conn.query_row(
            "SELECT count(*) FROM website_event_data",
            [],
            |row| row.get(0),
        )?
    } else {
        0
    };
    conn.execute_batch("CHECKPOINT;")?;
    drop(conn);
    Ok((events, properties))
}

fn main() -> anyhow::Result<()> {
    let events_total = events();
    let (events, _) = build("base", false, false)?;
    let (_, eav_rows) = build("eav", false, true)?;
    let (merged_events, _) = build("merged", true, false)?;

    let base = size_of(&path_of("base"));
    let eav = size_of(&path_of("eav"));
    let merged = size_of(&path_of("merged"));

    println!();
    println!("events: {events} (merged: {merged_events}) | the scale: {events_total}");
    println!("property rows (EAV): {eav_rows}");
    println!("the duckdb file — the event table alone: {base} bytes");
    println!("the duckdb file — EAV: {eav} bytes | merged: {merged} bytes");
    println!("(the duckdb file is not the fair measure — each column's last block is slack)");

    // The fair measure: Parquet, per column.
    let base_conn = Connection::open(path_of("base"))?;
    let eav_conn = Connection::open(path_of("eav"))?;
    let merged_conn = Connection::open(path_of("merged"))?;
    let (base_pq, _) = parquet_of(&base_conn, "base_pq", "SELECT * FROM website_event")?;
    let (eav_pq, eav_columns) =
        parquet_of(&eav_conn, "eav_pq", "SELECT * FROM website_event_data")?;
    let (merged_pq, merged_columns) =
        parquet_of(&merged_conn, "merged_pq", "SELECT * FROM website_event")?;

    let map_bytes: u64 = merged_columns
        .iter()
        .filter(|(name, _)| name.starts_with("props_"))
        .map(|(_, bytes)| bytes)
        .sum();
    let saving = if eav_pq == 0 {
        0.0
    } else {
        100.0 * (1.0 - map_bytes as f64 / eav_pq as f64)
    };

    println!();
    println!("parquet (zstd) — the event table alone: {base_pq} bytes");
    println!("parquet (zstd) — the EAV property table: {eav_pq} bytes");
    println!(
        "parquet (zstd) — the merged table: {merged_pq} bytes | the map columns: {map_bytes} bytes"
    );
    println!(
        "the merged shape saves {saving:.1}% of the property part ({} vs {eav_pq} bytes)",
        map_bytes
    );
    println!(
        "per property row: EAV {:.1} bytes | merged {:.2} bytes",
        eav_pq as f64 / eav_rows.max(1) as f64,
        map_bytes as f64 / eav_rows.max(1) as f64
    );
    println!();
    println!("the EAV property table, per column:");
    for (name, bytes) in &eav_columns {
        println!("  {name:16} {bytes:>12} bytes");
    }
    println!("the merged table, the map columns:");
    for (name, bytes) in &merged_columns {
        if name.starts_with("props_") || name == "has_props" || name.ends_with("_keys") || name.ends_with("_values") {
            println!("  {name:16} {bytes:>12} bytes");
        }
    }
    Ok(())
}
