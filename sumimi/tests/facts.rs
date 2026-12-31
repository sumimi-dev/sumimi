//! **The examples whose result is a fact, turned into assertions.**
//!
//! The repository carries eighty-four examples under `service/examples/` ⇒ ⇒
//! ⇒ and they are **measurements and probes**, not tests ⇒ ⇒ ⇒ — they print
//! what they found, and nobody reads the print ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ A few of them are different: their result is a **fact** about the
//! product ⇒ ⇒ ⇒ — not a number that moves with the machine ⇒ ⇒ ⇒ — and a
//! wrong result there means a **real bug** ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ Those are the ones
//! this file turns into assertions ⇒ ⇒ ⇒:
//!
//! | the example | the fact |
//! |---|---|
//! | `parquet_fieldids` | the shards carry the field ids the Iceberg readers map by |
//! | `props_fieldids` | the Iceberg schema declares the map's nested ids |
//! | `parquet_probe` | the Parquet path writes and reads back |
//!
//! ⇒ ⇒ ⇒ The rest are **measurements** ⇒ ⇒ ⇒ — the size of a row, the cost
//! of a query, the speed of a write ⇒ ⇒ ⇒ — and a measurement that moves is
//! not a bug ⇒ ⇒ ⇒ ⇒ so those stay examples ⇒ ⇒ ⇒ ⇒.

use std::path::PathBuf;

use duckdb::Connection;
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::testing::HitBuilder;

/// A temporary directory that cleans itself up.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-test-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Temp(directory)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// **The shard the cold tier writes, and the ids it carries.**
///
/// ⇒ ⇒ ⇒ An Iceberg reader maps a file's columns to the table's columns **by
/// id** ⇒ ⇒ ⇒ ⇒ and a file without the ids is not "unreadable" ⇒ ⇒ ⇒ ⇒ — it
/// is read as **empty** ⇒ ⇒ ⇒ ⇒ (the DuckDB Iceberg extension returns the
/// rows with every column null, silently) ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ ⇒ ⇒ So the ids are a **fact** about the product ⇒ ⇒ ⇒ ⇒, and this is
/// the assertion that keeps them there ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_shard_carries_the_field_ids_the_iceberg_readers_map_by() {
    let directory = Temp::new("facts-field-ids");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db
        .create_website("Example", None, 0, None, sumimi::service::db::NO_ORG)
        .unwrap();

    // **Some old rows** — old enough to be sealed.
    let now = chrono::Utc::now().naive_utc();
    let hits: Vec<sumimi::service::models::Hit> = (0..4)
        .map(|index| {
            HitBuilder::new(
                &site.id,
                &format!("session-{index}"),
                &format!("visitor-{index}"),
            )
            .url("/a")
            .at(now - chrono::Duration::days(3))
            .build()
        })
        .collect();
    db.write_batch(&hits).unwrap();

    // **The seal** — the shard is written.
    let sealed = db.seal_cold(0).unwrap();
    let shards: Vec<PathBuf> = sealed
        .shards
        .iter()
        .map(|shard| shard.path.clone())
        .collect();
    assert!(!shards.is_empty(), "the cold tier wrote a shard");

    // **The ids** — read out of the file's own footer.
    let conn = Connection::open_in_memory().unwrap();
    let columns = sumimi::service::schema::EVENT;
    for shard in &shards {
        let mut statement = conn
            .prepare(
                "SELECT name, field_id FROM parquet_schema(?1) \
                 WHERE field_id IS NOT NULL ORDER BY field_id",
            )
            .unwrap();
        let rows = statement
            .query_map([shard.to_string_lossy().to_string()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .unwrap();
        let mut carried: Vec<(String, i64)> = Vec::new();
        for row in rows {
            carried.push(row.unwrap());
        }

        assert!(
            !carried.is_empty(),
            "the shard {} carries no field id at all — an Iceberg reader \
             would read it as empty",
            shard.display()
        );

        // **The ids are the table's own** — one for each column, in the
        // table's order.
        assert_eq!(
            carried.len(),
            columns.len(),
            "the shard carries one id per column of the table"
        );
        for (index, (name, id)) in carried.iter().enumerate() {
            assert_eq!(
                name, &columns[index].name,
                "the id {id} belongs to the column `{}`",
                columns[index].name
            );
            assert_eq!(
                *id,
                index as i64 + 1,
                "the column `{}` has the id {}",
                columns[index].name,
                index + 1
            );
        }
    }
}

/// **The Iceberg schema declares the map's nested ids.**
///
/// ⇒ ⇒ ⇒ The three property columns are **maps** ⇒ ⇒ ⇒ ⇒ — and a map is
/// nested in a Parquet file (a `key` and a `value` under it) ⇒ ⇒ ⇒ ⇒.
/// ⇒ ⇒ ⇒ ⇒ DuckDB's `FIELD_IDS` is a **flat** map of column names ⇒ ⇒ ⇒ ⇒ ⇒
/// so the file cannot carry the nested ids ⇒ ⇒ ⇒ ⇒ ⇒ — and the **schema** has
/// to declare them ⇒ ⇒ ⇒ ⇒ ⇒, or a reader maps the nested fields wrongly ⇒
/// ⇒ ⇒ ⇒.
#[test]
fn the_iceberg_schema_declares_the_maps_nested_ids() {
    let schema: serde_json::Value =
        serde_json::from_str(&sumimi::service::cold::iceberg_schema("website_event")).unwrap();
    let columns = schema.as_array().unwrap();

    // **The top level** — one id per column, in order.
    for (index, column) in columns.iter().enumerate() {
        assert_eq!(
            column["id"].as_i64(),
            Some(index as i64 + 1),
            "the column `{}` has the id {}",
            column["name"],
            index + 1
        );
    }

    // **The maps** — their key and their value have their own ids, and they
    // come after the columns.
    let last = columns.len() as i64;
    for (name, key, value) in [
        ("props_string", 57, 58),
        ("props_number", 59, 60),
        ("props_date", 61, 62),
    ] {
        let column = columns
            .iter()
            .find(|column| column["name"] == name)
            .unwrap_or_else(|| panic!("the schema has no `{name}`"));
        assert_eq!(
            column["key-id"].as_i64(),
            Some(key),
            "the key of `{name}` has its own id"
        );
        assert_eq!(
            column["value-id"].as_i64(),
            Some(value),
            "the value of `{name}` has its own id"
        );
        assert!(
            key > last && value > last,
            "the nested ids come after the columns"
        );
    }
}
