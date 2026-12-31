//! **The site owner's own id** — the column is renamed, it stops being a hash,
//! and it keeps its place.
//!
//! **v15 → v16**: the column that holds the identity the site owner knows the
//! visitor by was `user_id` and held a **hash** of what the client sent; it is
//! `distinct_id` now and holds **what the client sent** (Umami's name, and
//! Umami's value).
//!
//! **Two things have to hold**: the column keeps its **place** (⇒ the field
//! ids of the columns after it do not move — the Parquet files and the
//! Iceberg schema keep their ids), and the old values are **dropped** (a hash
//! cannot be turned back into the id, and a column that holds both is a
//! column that means two things).

use std::path::PathBuf;

use sumimi::service::models::HitKind;
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::testing::HitBuilder;

/// A temporary database path.
fn temp_path(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-distinct-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// **The v15 shape** of the event table — the current one, with the column
/// that was renamed put back as it was.
fn event_columns_v15() -> String {
    sumimi::service::schema::columns_ddl(sumimi::service::schema::EVENT, &sumimi::service::db::Duck)
        .replace("distinct_id VARCHAR", "user_id UUID")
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

/// **An old file's column is renamed, and its values are gone.**
#[test]
fn the_old_column_is_renamed_and_its_values_are_dropped() {
    let path = temp_path("duckdb-migration");
    let site = "site-1";

    // The main file: the site and the bookkeeping — with the **old** version.
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::db::Duck,
        )
        .replace("region_header VARCHAR", "country_header VARCHAR");
        let meta =
            sumimi::service::schema::columns_ddl(sumimi::service::schema::META, &sumimi::service::db::Duck);
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, '', NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '15');"
        ))
        .unwrap();
    }

    // The site's own file: the events — the **v15** shape, with the old column.
    {
        let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = duckdb::Connection::open(&file).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events});",
            events = event_columns_v15(),
        ))
        .unwrap();
        conn.execute_batch(
            "INSERT INTO website_event \
                 (event_id, website_id, visit_id, session_id, user_id, created_at, url_path) \
             VALUES ('11111111-1111-1111-1111-111111111111', 'site-1',
                '22222222-2222-2222-2222-222222222222', '\\x0102030405060708'::BLOB,
                '33333333-3333-3333-3333-333333333333',
                TIMESTAMP '2026-12-01 00:00:00', '/signup');",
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

    // The column is renamed, and it is text now.
    let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
    let columns = column_types(&file, "website_event");
    let names: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        !names.contains(&"user_id"),
        "the old column must be gone: {names:?}"
    );
    let distinct = columns
        .iter()
        .find(|(name, _)| name == "distinct_id")
        .expect("the column is renamed");
    assert_eq!(distinct.1, "VARCHAR", "it holds what the client sent");

    // **The column keeps its place** — the columns after it do not move.
    let position = names.iter().position(|name| *name == "distinct_id").unwrap();
    let expected = sumimi::service::schema::EVENT
        .iter()
        .position(|column| column.name == "distinct_id")
        .unwrap();
    assert_eq!(position, expected, "the field ids must not move");

    // **The old value is gone** — it was a hash, and the hash cannot be turned
    // back into the id.
    let conn = duckdb::Connection::open(&file).unwrap();
    let values: Vec<(String, Option<String>)> = {
        let mut stmt = conn
            .prepare("SELECT event_id::VARCHAR, distinct_id FROM website_event")
            .unwrap();
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))
            .unwrap();
        rows.map(|row| row.unwrap()).collect()
    };
    assert_eq!(values.len(), 1, "the event must still be there: {values:?}");
    assert_eq!(
        values[0].1, None,
        "the old hash is not the site owner's id any more"
    );
}

/// **What the client sent is what is stored** — the raw id, not a hash.
#[test]
fn the_id_is_stored_as_it_was_sent() {
    let path = temp_path("duckdb-raw");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    let hit = HitBuilder::new(&website, "s1", "v1")
        .kind(HitKind::Event)
        .name("signup")
        .user("user@example.com")
        .build();
    db.write_batch(std::slice::from_ref(&hit)).unwrap();

    let rows = sumimi::service::testing::DeepRead::rows(&db, &website).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        rows[0].hit.distinct_id.as_deref(),
        Some("user@example.com"),
        "the id is stored as it was sent"
    );
}
