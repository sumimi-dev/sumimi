//! **The geography's columns are renamed, and the subdivision holds a code.**
//!
//! **v16 → v17**: the column that held the two-letter code was `country` and
//! is `region` now; the column that held the subdivision's *name* was `region`
//! and is `subdivision` now, and it holds the subdivision's **code**.
//!
//! The columns keep their places (the field ids do not move), and the old
//! values are dropped — a name is not a code.

use std::path::PathBuf;

use sumimi_service::pool::Db;

/// A temporary database path.
fn temp_path(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-geo-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// **The v16 shape** of the event table — the current one, with the columns
/// that were renamed put back as they were.
fn event_columns_v16() -> String {
    sumimi_service::schema::columns_ddl(sumimi_service::schema::EVENT, &sumimi_service::db::Duck)
        .replace("region VARCHAR", "country VARCHAR")
        .replace("subdivision VARCHAR", "region VARCHAR")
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

/// **An old file's columns are renamed, and the old subdivision is gone.**
#[test]
fn the_columns_are_renamed_and_the_old_subdivision_is_dropped() {
    let path = temp_path("duckdb-migration");
    let site = "site-1";

    // The main file: the site and the bookkeeping — with the **old** version.
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        let website = sumimi_service::schema::columns_ddl(
            sumimi_service::schema::WEBSITE,
            &sumimi_service::db::Duck,
        )
        .replace("region_header VARCHAR", "country_header VARCHAR");
        let meta = sumimi_service::schema::columns_ddl(
            sumimi_service::schema::META,
            &sumimi_service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, 'CF-IPCountry', NULL);
             INSERT INTO meta VALUES ('schema_version', '16');"
        ))
        .unwrap();
    }

    // The site's own file: the events — the **v16** shape, with the old
    // columns.
    {
        let file = sumimi_service::db::site_path(&path, site, "duckdb");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = duckdb::Connection::open(&file).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events});",
            events = event_columns_v16(),
        ))
        .unwrap();
        conn.execute_batch(
            "INSERT INTO website_event \
                 (event_id, website_id, visit_id, session_id, created_at, url_path, country, region) \
             VALUES ('11111111-1111-1111-1111-111111111111', 'site-1',
                '22222222-2222-2222-2222-222222222222', '\\x0102030405060708'::BLOB,
                TIMESTAMP '2026-12-01 00:00:00', '/signup', 'TW', 'Taipei City');",
        )
        .unwrap();
    }

    // Opening the instance migrates it.
    let _db = Db::open(&path, "256MB").unwrap();

    // The columns are renamed.
    let file = sumimi_service::db::site_path(&path, site, "duckdb");
    let columns = column_types(&file, "website_event");
    let names: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        !names.contains(&"country"),
        "the old column must be gone: {names:?}"
    );

    // **The columns keep their places** — the columns after them do not move.
    for name in ["region", "subdivision"] {
        let position = names.iter().position(|other| *other == name).unwrap();
        let expected = sumimi_service::schema::EVENT
            .iter()
            .position(|column| column.name == name)
            .unwrap();
        assert_eq!(position, expected, "the field ids of {name} must not move");
    }

    // **The code keeps its value**, and **the old name is gone**.
    let conn = duckdb::Connection::open(&file).unwrap();
    let values: Vec<(Option<String>, Option<String>)> = {
        let mut stmt = conn
            .prepare("SELECT region, subdivision FROM website_event")
            .unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .unwrap();
        rows.map(|row| row.unwrap()).collect()
    };
    assert_eq!(values.len(), 1, "the event must still be there: {values:?}");
    assert_eq!(
        values[0].0,
        Some("TW".to_string()),
        "the code is the code it was"
    );
    assert_eq!(
        values[0].1, None,
        "the old subdivision was a name, and the column holds a code now"
    );
}

/// **The header's column is renamed, and the header it names does not change.**
#[test]
fn the_header_column_is_renamed_and_its_value_stays() {
    let path = temp_path("duckdb-header");
    let site = "site-1";

    {
        let conn = duckdb::Connection::open(&path).unwrap();
        let website = sumimi_service::schema::columns_ddl(
            sumimi_service::schema::WEBSITE,
            &sumimi_service::db::Duck,
        )
        .replace("region_header VARCHAR", "country_header VARCHAR");
        let meta = sumimi_service::schema::columns_ddl(
            sumimi_service::schema::META,
            &sumimi_service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, 'CF-IPCountry', NULL);
             INSERT INTO meta VALUES ('schema_version', '16');"
        ))
        .unwrap();
    }

    let _db = Db::open(&path, "256MB").unwrap();

    let conn = duckdb::Connection::open(&path).unwrap();
    let header: Option<String> = conn
        .query_row("SELECT region_header FROM website", [], |row| {
            row.get::<_, Option<String>>(0)
        })
        .unwrap();
    assert_eq!(
        header,
        Some("CF-IPCountry".to_string()),
        "the header is the header the proxy sends"
    );
}
