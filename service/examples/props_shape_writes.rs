//! **The two shapes, written through the product's path.**
//!
//! The bytes and the reads are measured ([`props_shape_bytes`],
//! [`props_shape_queries`]); this measures the **writing** — the part where
//! the map shape is supposed to win: **one appender instead of two**.
//!
//! **The path is the product's.** The rows are built by
//! `db::event_row` — the same function the server uses — and written with the
//! crate's appender, a batch at a time, exactly as `reports::write_batch`
//! does:
//!
//! | | 写 |
//! |---|---|
//! | **EAV** | two appenders: `website_event` and `event_data` |
//! | **map** | one appender: `website_event` with three map columns |
//!
//! The hits are the real traffic's shape: **24% of them carry properties**,
//! and those carry 2.8 properties each.
//!
//! ```bash
//! cargo run --release --example props_shape_writes -p sumimi-service -- eav
//! cargo run --release --example props_shape_writes -p sumimi-service -- merged
//! ```
//!
//! One process per shape, so the peak RSS belongs to that shape alone.

use std::time::Instant;

use duckdb::types::{OrderedMap, TimeUnit, Value};
use duckdb::Connection;
use sumimi_service::models::{Hit, HitKind, Property, PropertyValue};

/// How many hits.
const EVENTS: usize = 1_000_000;

/// The batch size the writer uses by default.
const BATCH: usize = 1_000;

/// The hits of one batch: the real traffic's shape.
///
/// **24% of the hits carry properties** (the share the real traffic has), and
/// those carry 2.8 properties each (four slots).
fn hits(start: usize) -> Vec<Hit> {
    let base = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    (start..start + BATCH)
        .map(|g| {
            let mut hit = Hit {
                website_id: "site-1".to_string(),
                kind: HitKind::Event,
                created_at: base + chrono::Duration::seconds(g as i64),
                url: Some(format!("/p-{}", g % 50)),
                name: Some(format!("event-{}", g % 50)),
                country: Some(format!("c-{}", g % 30)),
                lcp: Some(((g % 10000) as f64) / 100.0),
                ..Hit::default()
            };
            if g % 100 < 24 {
                if g % 5 < 4 {
                    hit.properties.push(Property {
                        key: "price".to_string(),
                        value: PropertyValue::Number(((g % 1000) as f64) / 10.0),
                    });
                }
                if g % 5 < 3 {
                    hit.properties.push(Property {
                        key: "sku".to_string(),
                        value: PropertyValue::Text(format!("sku-{}", g % 50)),
                    });
                }
                if g % 5 < 2 {
                    hit.properties.push(Property {
                        key: "order_date".to_string(),
                        value: PropertyValue::Date(base + chrono::Duration::seconds(g as i64)),
                    });
                }
            }
            hit
        })
        .collect()
}

/// The three maps of one hit — the properties, grouped by the type of the
/// value.
///
/// **One key, one value**: a key that comes twice keeps the last one (the
/// DuckDB map refuses duplicates).
fn maps_of(hit: &Hit) -> (Value, Value, Value) {
    let mut strings: Vec<(Value, Value)> = Vec::new();
    let mut numbers: Vec<(Value, Value)> = Vec::new();
    let mut dates: Vec<(Value, Value)> = Vec::new();
    for property in &hit.properties {
        let key = Value::Text(property.key.clone());
        let value = match &property.value {
            PropertyValue::Text(text) => {
                strings.push((key, Value::Text(text.clone())));
                continue;
            }
            PropertyValue::Number(number) => Value::Double(*number),
            PropertyValue::Date(date) => Value::Timestamp(TimeUnit::Microsecond, date.and_utc().timestamp_micros()),
        };
        match &property.value {
            PropertyValue::Number(_) => numbers.push((key, value)),
            _ => dates.push((key, value)),
        }
    }
    (
        Value::Map(OrderedMap::from(strings)),
        Value::Map(OrderedMap::from(numbers)),
        Value::Map(OrderedMap::from(dates)),
    )
}

/// Is the map empty?
fn is_empty(map: &Value) -> bool {
    match map {
        Value::Map(entries) => entries.iter().next().is_none(),
        _ => true,
    }
}

/// The six lists of the parallel-array shape (`PROPS_SHAPE=arrays`).
///
/// The keys and the values in two parallel lists.
fn arrays_of(hit: &Hit) -> Vec<Value> {
    let mut string_keys: Vec<Value> = Vec::new();
    let mut string_values: Vec<Value> = Vec::new();
    let mut number_keys: Vec<Value> = Vec::new();
    let mut number_values: Vec<Value> = Vec::new();
    let mut date_keys: Vec<Value> = Vec::new();
    let mut date_values: Vec<Value> = Vec::new();
    for property in &hit.properties {
        let key = Value::Text(property.key.clone());
        match &property.value {
            PropertyValue::Text(text) => {
                string_keys.push(key);
                string_values.push(Value::Text(text.clone()));
            }
            PropertyValue::Number(number) => {
                number_keys.push(key);
                number_values.push(Value::Double(*number));
            }
            PropertyValue::Date(date) => {
                date_keys.push(key);
                date_values.push(Value::Timestamp(
                    TimeUnit::Microsecond,
                    date.and_utc().timestamp_micros(),
                ));
            }
        }
    }
    vec![
        Value::List(string_keys),
        Value::List(string_values),
        Value::List(number_keys),
        Value::List(number_values),
        Value::List(date_keys),
        Value::List(date_values),
    ]
}

/// The columns of the event table **without the properties** — the v0.6
/// shape, which the EAV baseline is measured against.
///
/// **The property columns come last** (see `crate::schema::EVENT`), so the
/// old table is the new one without its last four columns.
fn event_columns_v06() -> String {
    let columns: Vec<sumimi_service::schema::Column> = sumimi_service::schema::EVENT
        .iter()
        .filter(|column| {
            !column.name.starts_with("props_") && column.name != sumimi_service::props::FLAG
        })
        .copied()
        .collect();
    sumimi_service::schema::columns_ddl(&columns, &sumimi_service::db::Duck)
}

/// How many columns the v0.6 table has.
fn v06_columns() -> usize {
    sumimi_service::schema::EVENT
        .iter()
        .filter(|column| {
            !column.name.starts_with("props_") && column.name != sumimi_service::props::FLAG
        })
        .count()
}

/// The tables of one shape.
fn create(conn: &Connection, shape: &str) -> anyhow::Result<()> {
    if shape == "eav" {
        let events = event_columns_v06();
        conn.execute_batch(&format!("CREATE TABLE website_event ({events});"))?;
        conn.execute_batch(&format!(
            "CREATE TABLE website_event_data ({});",
            sumimi_service::schema::columns_ddl(
                sumimi_service::schema::EVENT_DATA,
                &sumimi_service::db::Duck,
            )
        ))?;
    } else if std::env::var("PROPS_SHAPE").as_deref() == Ok("arrays") {
        let events = event_columns_v06();
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events}, \
             string_keys VARCHAR[], string_values VARCHAR[], \
             number_keys VARCHAR[], number_values DOUBLE[], \
             date_keys VARCHAR[], date_values TIMESTAMP[]);"
        ))?;
    } else {
        // **The product's table** — the map columns are in the schema now.
        let events = sumimi_service::db::event_columns_ddl();
        conn.execute_batch(&format!("CREATE TABLE website_event ({events});"))?;
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let shape = std::env::args().nth(1).unwrap_or_else(|| "eav".to_string());
    // `bare`: the same rows without the properties — the baseline each shape
    // is measured against.
    let bare = std::env::args().nth(2).as_deref() == Some("bare");
    // `null`: the map columns hold NULL instead of an empty map when the hit
    // has no property of that type (the validity mask instead of a container).
    let null_maps = std::env::args().nth(2).as_deref() == Some("null");
    let arrays = std::env::var("PROPS_SHAPE").as_deref() == Ok("arrays");
    let shape = if arrays { "arrays".to_string() } else { shape };
    let path = format!("/tmp/props_write_{shape}.duckdb");
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path)?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    create(&conn, &shape)?;

    let ids = sumimi_service::event_id::Generator::new(1);
    let started = Instant::now();
    let mut properties_written: u64 = 0;

    for start in (0..EVENTS).step_by(BATCH) {
        let hits = hits(start);
        if shape == "eav" && bare {
            // The events only: no property rows at all.
            let mut appender = conn.appender("website_event")?;
            for hit in &hits {
                let id = ids.next();
                let kind = hit.kind.as_str();
                let session = sumimi_service::ua::visitor_bytes(&hit.visitor_id);
                // The v0.6 table has no property columns — the row is the
                // product's row without its last four columns.
                let empty = sumimi_service::db::MapValues::empty();
                let mut row = sumimi_service::db::event_row(&id, hit, &kind, &session, &empty);
                row.truncate(v06_columns());
                appender.append_row(&row[..])?;
            }
            appender.flush()?;
        } else if shape == "eav" {
            // Two appenders — the server's path.
            let mut appender = conn.appender("website_event")?;
            let mut properties = conn.appender("website_event_data")?;
            for hit in &hits {
                let id = ids.next();
                let kind = hit.kind.as_str();
                let session = sumimi_service::ua::visitor_bytes(&hit.visitor_id);
                let empty = sumimi_service::db::MapValues::empty();
                let mut row = sumimi_service::db::event_row(&id, hit, &kind, &session, &empty);
                row.truncate(v06_columns());
                appender.append_row(&row[..])?;
                for property in &hit.properties {
                    let (text, number, date): (
                        Option<String>,
                        Option<f64>,
                        Option<chrono::NaiveDateTime>,
                    ) = match &property.value {
                        PropertyValue::Text(value) => (Some(value.clone()), None, None),
                        PropertyValue::Number(value) => (None, Some(*value), None),
                        PropertyValue::Date(value) => (None, None, Some(*value)),
                    };
                    let data_type: &'static str = property.value.data_type();
                    let row: [&dyn duckdb::ToSql; 11] = [
                        &id,
                        &hit.website_id,
                        &session,
                        &hit.url,
                        &hit.name,
                        &hit.created_at,
                        &property.key,
                        &text,
                        &number,
                        &date,
                        &data_type,
                    ];
                    properties.append_row(&row[..])?;
                    properties_written += 1;
                }
            }
            appender.flush()?;
            properties.flush()?;
        } else if std::env::var("PROPS_SHAPE").as_deref() == Ok("arrays") {
            // One appender — the parallel-array shape.
            let mut appender = conn.appender("website_event")?;
            for hit in &hits {
                let id = ids.next();
                let kind = hit.kind.as_str();
                let session = sumimi_service::ua::visitor_bytes(&hit.visitor_id);
                let lists = arrays_of(hit);
                let empty = sumimi_service::db::MapValues::empty();
                let mut row = sumimi_service::db::event_row(&id, hit, &kind, &session, &empty);
                row.truncate(v06_columns());
                for list in &lists {
                    row.push(list);
                }
                appender.append_row(&row[..])?;
                properties_written += hit.properties.len() as u64;
            }
            appender.flush()?;
        } else {
            // One appender — the map shape.
            let mut appender = conn.appender("website_event")?;
            for hit in &hits {
                let id = ids.next();
                let kind = hit.kind.as_str();
                let session = sumimi_service::ua::visitor_bytes(&hit.visitor_id);
                // **The product's path** — the maps are built by the shared
                // code (`crate::props`), and the empty ones are NULL.
                let props = sumimi_service::props::Props::of(&hit.properties);
                let values = sumimi_service::db::MapValues::of(&props);
                let row = sumimi_service::db::event_row(&id, hit, &kind, &session, &values);
                appender.append_row(&row[..])?;
                properties_written += hit.properties.len() as u64;
            }
            appender.flush()?;
        }
    }

    let elapsed = started.elapsed();
    let mode = if bare {
        "bare"
    } else if null_maps {
        "null"
    } else {
        "full"
    };
    conn.execute_batch("CHECKPOINT;")?;
    let size = std::fs::metadata(&path)?.len();

    println!(
        "{shape:6} | {mode} | duckdb {version} | {EVENTS} hits | {properties_written} properties | \
         {:.2} s | {:.0} hits/s | the file: {size} bytes",
        elapsed.as_secs_f64(),
        EVENTS as f64 / elapsed.as_secs_f64(),
    );
    Ok(())
}
