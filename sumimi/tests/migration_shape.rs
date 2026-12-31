//! The migration's shape: **the same rows in, the same bytes out.**
//!
//! The migration reads somebody else's database and writes the rows into the
//! instance's cold tier ⇒ ⇒ ⇒ and the middle of that path is a **Parquet
//! file** — the "shaped" file the rows are cut out of ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ The sample of the source is a **fixed file**
//! (`service/tests/fixtures/umami_sample.sql`) ⇒ ⇒ ⇒ — Umami v2's own tables
//! and a fixed set of rows ⇒ ⇒ ⇒ — and the shape is the product's **own
//! script** (`service/src/migrate/umami.sql`) ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ And the assertion is **byte for byte** ⇒ ⇒ ⇒: two runs, on the same
//! machine, with the same sample ⇒ ⇒ ⇒ must write the **same file** ⇒ ⇒ ⇒.
//! ⇒ ⇒ ⇒ "The numbers are close" is not the claim — the claim is that the
//! import is **reproducible** ⇒ ⇒ ⇒.

use std::path::Path;

use duckdb::Connection;

/// **The sample** — Umami's tables and a fixed set of rows.
const SAMPLE: &str = include_str!("fixtures/umami_sample.sql");

/// **The shape** — the product's own script.
const SCRIPT: &str = include_str!("../src/service/migrate/umami.sql");

/// **The instance's half of the event ids** — twenty hex characters.
const EVENT_HEX: &str = "0102030405060708090a";

/// **The instance's half of the visit ids** — twenty hex characters.
const VISIT_HEX: &str = "0b0c0d0e0f1011121314";

/// **The counter the imported event ids start at.**
const EVENT_OFFSET: u64 = 100;

/// **The counter the imported visit ids start at.**
const VISIT_OFFSET: u64 = 200;

/// **The script, with the placeholders filled in** — the way the product
/// fills them in (`service/src/migrate.rs`, `shape`).
fn shape() -> String {
    SCRIPT
        .replace("{umami}", "umami_source")
        .replace("{event_hex}", EVENT_HEX)
        .replace("{visit_hex}", VISIT_HEX)
        .replace("{event_offset}", &EVENT_OFFSET.to_string())
        .replace("{visit_offset}", &VISIT_OFFSET.to_string())
}

/// **Shape the sample once** — and give back the bytes that were written.
fn shape_once(out: &Path) -> Vec<u8> {
    let _ = std::fs::remove_file(out);
    let conn = Connection::open_in_memory().unwrap();

    // **The source** — the fixed sample, in the tables the product makes.
    conn.execute_batch(SAMPLE).unwrap();

    let script = shape();
    let quoted = out.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!(
        "COPY ({script}) TO '{quoted}' (FORMAT PARQUET, COMPRESSION zstd)"
    ))
    .unwrap();

    std::fs::read(out).unwrap()
}

/// **Two runs, one sample, the same bytes.**
///
/// ⇒ ⇒ ⇒ The shaped file is the migration's own intermediate ⇒ ⇒ ⇒ — the
/// rows are cut out of it, site by site ⇒ ⇒ ⇒ — so if it is not reproducible,
/// the import is not reproducible either ⇒ ⇒ ⇒.
#[test]
fn the_shape_of_a_fixed_sample_is_byte_identical_twice() {
    let directory = std::env::temp_dir().join(format!(
        "sumimi-test-migration-shape-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();

    let first = shape_once(&directory.join("first.parquet"));
    let second = shape_once(&directory.join("second.parquet"));

    assert!(!first.is_empty(), "the first run wrote something");
    assert_eq!(
        first.len(),
        second.len(),
        "the two runs must write the same number of bytes"
    );
    assert_eq!(
        first, second,
        "the two runs must write the same bytes — the import has to be \
         reproducible"
    );

    let _ = std::fs::remove_dir_all(&directory);
}

/// **The shape of the fixed sample is the shape the product promises.**
///
/// ⇒ ⇒ ⇒ Not "the file is there" ⇒ ⇒ ⇒ — the **facts** are: the three rows
/// are there ⇒ ⇒ ⇒, the ids are the instance's own ⇒ ⇒ ⇒ (the half and the
/// counter ⇒ ⇒ ⇒), the visitor is Umami's own id, hashed the way the product
/// hashes it ⇒ ⇒ ⇒, and the properties are in the maps ⇒ ⇒ ⇒.
#[test]
fn the_shape_of_the_fixed_sample_carries_the_facts() {
    let directory = std::env::temp_dir().join(format!(
        "sumimi-test-migration-facts-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let out = directory.join("shaped.parquet");
    shape_once(&out);

    let conn = Connection::open_in_memory().unwrap();
    let path = out.to_string_lossy().to_string();

    // **The rows** — three page views, two visits.
    let rows: i64 = conn
        .query_row(
            "SELECT count(*) FROM read_parquet(?1)",
            [path.clone()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 3, "the sample's three rows are there");

    let visits: i64 = conn
        .query_row(
            "SELECT count(DISTINCT visit_id) FROM read_parquet(?1)",
            [path.clone()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(visits, 2, "the sample's two visits are there");

    // **The event id** — the instance's half and the counter.
    // 101 is the first imported event (the counter starts at the offset), and
    // the half is the instance's own.
    let expected_event = "01020304-0506-0708-090a-000000000065";
    let first_event: String = conn
        .query_row(
            "SELECT event_id::VARCHAR FROM read_parquet(?1) ORDER BY created_at LIMIT 1",
            [path.clone()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        first_event, expected_event,
        "the event id is the instance's half and the counter"
    );

    // **The visit id** — the visit's own half, and the counter starts at the
    // visit offset (200).
    let expected_visit = "0b0c0d0e-0f10-1112-1314-0000000000c9";
    let first_visit: String = conn
        .query_row(
            "SELECT visit_id::VARCHAR FROM read_parquet(?1) ORDER BY created_at LIMIT 1",
            [path.clone()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        first_visit, expected_visit,
        "the visit id is the visit's half and the counter"
    );

    // **The visitor** — Umami's own id, hashed the way the product hashes it:
    // the first eight bytes of the md5 of the session id.
    let session: String = conn
        .query_row(
            "SELECT hex(session_id) FROM read_parquet(?1) ORDER BY created_at LIMIT 1",
            [path.clone()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        session, "B5B6540881FB0CD1",
        "the visitor is the first eight bytes of the hash of Umami's own id"
    );

    // **And the hash is the rule** — the first eight bytes of the md5 of
    // Umami's own session id **as the bytes it is** (the shape casts it to a
    // blob first, and the hash is over those bytes).
    let hashed: String = conn
        .query_row(
            "SELECT substr(md5(CAST(from_hex('44444444444444448444444444444444') \
             AS BLOB)::VARCHAR), 1, 16)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        session.to_lowercase(),
        hashed.to_lowercase(),
        "the visitor is the hash of Umami's own session id, the way the \
         product hashes it"
    );

    // **The properties** — Umami's own rows, in the maps.
    let props: String = conn
        .query_row(
            "SELECT props_string::VARCHAR FROM read_parquet(?1) \
             WHERE event_id::VARCHAR = ?2",
            [path.clone(), expected_event.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        props.contains("plan") && props.contains("pro"),
        "the string properties are in the map: {props}"
    );

    let numbers: String = conn
        .query_row(
            "SELECT props_number::VARCHAR FROM read_parquet(?1) \
             WHERE event_id::VARCHAR = ?2",
            [path.clone(), expected_event.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        numbers.contains("amount") && numbers.contains("12.5"),
        "the number properties are in the map: {numbers}"
    );

    let _ = std::fs::remove_dir_all(&directory);
}
