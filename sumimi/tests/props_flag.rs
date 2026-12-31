//! **The flag becomes a level, and the mask column appears.**
//!
//! **v17 → v18**: `has_props` was a boolean — "does the row have properties" —
//! and is a small integer now: the **level** the properties are at (0 none ·
//! 1 event · 2 session · 3 visit). The values carry over: TRUE was the event
//! level, and is 1 now.
//!
//! The mask column — the site's own acceleration bits — is added, empty.

use std::path::PathBuf;

use sumimi::service::models::{HitKind, Property, PropertyValue};
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::testing::HitBuilder;

/// A temporary database path.
fn temp_path(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-flag-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// **The v17 shape** of the event table — the current one, with the flag put
/// back as it was and the mask column taken away.
fn event_columns_v17() -> String {
    let columns = sumimi::service::schema::columns_ddl(
        sumimi::service::schema::EVENT,
        &sumimi::service::db::Duck,
    );
    let columns = columns.replace(
        &format!("{} INTEGER NOT NULL DEFAULT 0", sumimi::service::props::MASK),
        "",
    );
    columns.replace(
        &format!(
            "{} INTEGER NOT NULL DEFAULT 0",
            sumimi::service::props::FLAG
        ),
        &format!("{} BOOLEAN NOT NULL DEFAULT FALSE", sumimi::service::props::FLAG),
    )
}

/// The columns of a table, as DuckDB spells them.
fn column_types(path: &std::path::Path, table: &str) -> Vec<(String, String)> {
    let conn = duckdb::Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT column_name, data_type FROM information_schema.columns \
             WHERE table_name = ?1 ORDER BY ordinal_position",
        )
        .unwrap();
    let rows = stmt
        .query_map([table], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .unwrap();
    rows.map(|row| row.unwrap()).collect()
}

/// **An old file's flag becomes a level, and the mask column appears.**
#[test]
fn the_flag_becomes_a_level_and_the_mask_appears() {
    let path = temp_path("duckdb-migration");
    let site = "site-1";

    // The main file: the site and the bookkeeping — with the **old** version.
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::db::Duck,
        );
        let meta = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::META,
            &sumimi::service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, NULL, NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '17');"
        ))
        .unwrap();
    }

    // The site's own file: the events — the **v17** shape, with the boolean
    // flag and without the mask.
    {
        let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = duckdb::Connection::open(&file).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events});",
            events = event_columns_v17(),
        ))
        .unwrap();
        conn.execute_batch(
            "INSERT INTO website_event \
                 (event_id, website_id, visit_id, session_id, created_at, url_path, has_props) \
             VALUES ('11111111-1111-1111-1111-111111111111', 'site-1',
                '22222222-2222-2222-2222-222222222222', '\\x0102030405060708'::BLOB,
                TIMESTAMP '2026-12-01 00:00:00', '/signup', TRUE);",
        )
        .unwrap();
    }

    // Opening the instance migrates it.
    let db = Db::open(&path, "256MB").unwrap();

    // **The instance is closed** ⇒ ⇒ ⇒ — the check below opens the site's
    // file again ⇒ ⇒ ⇒ ⇒ and on Windows the file is held **exclusively**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the second open fails ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (on Unix the
    // engine allows it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(db);
    let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
    let columns = column_types(&file, "website_event");
    let names: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();

    // **The flag is a number now**, and it keeps its place.
    let flag = columns
        .iter()
        .find(|(name, _)| name == sumimi::service::props::FLAG)
        .expect("the flag is there");
    assert_eq!(flag.1, "INTEGER", "the flag is a level now");
    let position = names
        .iter()
        .position(|name| *name == sumimi::service::props::FLAG)
        .unwrap();
    let expected = sumimi::service::schema::EVENT
        .iter()
        .position(|column| column.name == sumimi::service::props::FLAG)
        .unwrap();
    assert_eq!(position, expected, "the field ids must not move");

    // **The mask column is there**, at the end.
    let mask = columns
        .iter()
        .find(|(name, _)| name == sumimi::service::props::MASK)
        .expect("the mask column is there");
    assert_eq!(mask.1, "INTEGER");
    assert_eq!(
        names.last().copied(),
        Some(sumimi::service::props::MASK),
        "the mask is the last column: {names:?}"
    );

    // **The values carry over**: TRUE was the event level, and is 1 now.
    let conn = duckdb::Connection::open(&file).unwrap();
    let values: Vec<(i64, i64)> = {
        let mut stmt = conn
            .prepare("SELECT has_props, props_mask FROM website_event")
            .unwrap();
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
            .unwrap();
        rows.map(|row| row.unwrap()).collect()
    };
    assert_eq!(values.len(), 1, "the event must still be there: {values:?}");
    assert_eq!(values[0].0, 1, "TRUE was the event level");
    assert_eq!(values[0].1, 0, "the mask is empty");
}

/// **The flag says which level the properties are at.**
#[test]
fn the_flag_says_the_level() {
    let path = temp_path("duckdb-write");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    // An event with a property, and one without.
    let with = HitBuilder::new(&website, "s1", "v1")
        .kind(HitKind::Event)
        .name("signup")
        .properties([Property {
            key: "plan".to_string(),
            value: PropertyValue::Text("pro".to_string()),
        }])
        .build();
    let without = HitBuilder::new(&website, "s1", "v2")
        .kind(HitKind::Event)
        .name("pageview")
        .build();
    db.write_batch(&[with, without]).unwrap();

    // **The instance is closed** ⇒ ⇒ ⇒ — the check below opens the site's
    // file again ⇒ ⇒ ⇒ ⇒ and on Windows the file is held **exclusively**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the second open fails ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (on Unix the
    // engine allows it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(db);
    let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, &website, "duckdb");
    let conn = duckdb::Connection::open(&file).unwrap();
    let levels: Vec<i64> = {
        let mut stmt = conn
            .prepare("SELECT has_props FROM website_event ORDER BY event_name")
            .unwrap();
        let rows = stmt
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap();
        rows.map(|row| row.unwrap()).collect()
    };
    assert_eq!(levels.len(), 2, "{levels:?}");
    // **The rows come in the order of their names**: the page view (no
    // property) first, the signup (one property) second.
    assert_eq!(
        levels,
        vec![sumimi::service::props::LEVEL_NONE, sumimi::service::props::LEVEL_EVENT],
        "the event with a property is at the event level, the other one is at none"
    );
}
