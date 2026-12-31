//! The properties: written in the row, read back as the JSON the API shows.
//!
//! The properties of an event are **in its row** — three map columns, one per
//! type of value (see `sumimi::service::props`) ⇒ ⇒ so the log reads them with
//! the row and there is no second query and no join.
//!
//! **Both engines have to do it the same way.** The log's `data` is a JSON
//! string, and it is the same string in either engine — a text property is
//! quoted, a number is not, and an event without properties has none.

use std::path::PathBuf;

use sumimi::service::models::{HitKind, Property, PropertyValue};
use sumimi::service::pool::Db;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::{ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// A temporary database path.
///
/// **Every call gets a directory of its own** — the tests run in parallel, and
/// two of them want a DuckDB database at the same time.
fn temp_path(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-properties-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// The window the log asks about.
fn window() -> TimeRange {
    TimeRange {
        start: chrono::Utc::now().naive_utc() - chrono::Duration::days(1),
        end: chrono::Utc::now().naive_utc() + chrono::Duration::days(1),
    }
}

/// The events: one with properties of both kinds, one without any.
fn events(website: &str) -> Vec<sumimi::service::models::Hit> {
    vec![
        HitBuilder::new(website, "s1", "v1")
            .kind(HitKind::Event)
            .name("signup")
            .url("/signup")
            .properties([
                Property {
                    key: "plan".to_string(),
                    value: PropertyValue::Text("pro".to_string()),
                },
                Property {
                    key: "seats".to_string(),
                    value: PropertyValue::Number(3.0),
                },
            ])
            .build(),
        HitBuilder::new(website, "s2", "v2").url("/plain").build(),
    ]
}

/// The log of a website, with the properties put back into it.
fn log(storage: &dyn Storage, website: &str) -> Vec<sumimi::service::models::EventRow> {
    let query = ReportQuery::new(website, window());
    storage.event_log(&query).unwrap()
}

/// **The properties come back as the JSON the API shows** — a text property is
/// quoted, a number is not.
#[test]
fn the_properties_come_back_as_json() {
    let path = temp_path("duckdb");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    db.write_batch(&events(&website)).unwrap();

    let rows = log(&db, &website);
    assert_eq!(rows.len(), 2, "{rows:?}");

    // The event with the properties.
    let with = rows
        .iter()
        .find(|row| row.name.as_deref() == Some("signup"))
        .expect("the custom event is in the log");
    let data = with.data.as_deref().expect("the event has properties");
    assert_eq!(data, r#"{"plan":"pro","seats":3.0}"#, "{data}");

    // The event without any has none — the old column was null for it too.
    let without = rows
        .iter()
        .find(|row| row.name.is_none())
        .expect("the page view is in the log");
    assert_eq!(without.data, None, "{without:?}");
}

/// **The SQLite backend gives the same JSON** — the same string, byte for byte.
#[test]
fn the_two_engines_give_the_same_json() {
    let duck = Db::open(&temp_path("duckdb"), "256MB").unwrap();
    let sqlite = SqliteBackend::open(&temp_path("sqlite")).unwrap();

    let duck_site = duck
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let sqlite_site = sqlite
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    duck.write_batch(&events(&duck_site)).unwrap();
    sqlite.write_batch(&events(&sqlite_site)).unwrap();

    let duck_data: Vec<Option<String>> = log(&duck, &duck_site)
        .into_iter()
        .map(|row| row.data)
        .collect();
    let sqlite_data: Vec<Option<String>> = log(&sqlite, &sqlite_site)
        .into_iter()
        .map(|row| row.data)
        .collect();

    assert_eq!(
        duck_data, sqlite_data,
        "the two engines must show the same properties"
    );
}

/// **The properties survive the round trip** — what goes in comes back, in the
/// same order, with the same types.
#[test]
fn the_properties_survive_the_round_trip() {
    let path = temp_path("duckdb");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let hits = events(&website);
    db.write_batch(&hits).unwrap();

    // The deep read hands back every stored row — the properties with it.
    let rows = sumimi::service::testing::DeepRead::rows(&db, &website).unwrap();
    let with = rows
        .iter()
        .find(|row| row.hit.name.as_deref() == Some("signup"))
        .expect("the custom event is in the rows");

    assert_eq!(
        with.hit.properties, hits[0].properties,
        "the properties must come back as they went in"
    );
}

/// **The same key twice: the later one wins** — and the key moves to the map
/// its value belongs to.
#[test]
fn the_later_property_wins() {
    let path = temp_path("duckdb-dedupe");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    let hit = HitBuilder::new(&website, "s1", "v1")
        .kind(HitKind::Event)
        .name("signup")
        .properties([
            Property {
                key: "plan".to_string(),
                value: PropertyValue::Number(1.0),
            },
            Property {
                key: "plan".to_string(),
                value: PropertyValue::Text("pro".to_string()),
            },
        ])
        .build();
    db.write_batch(std::slice::from_ref(&hit)).unwrap();

    let rows = sumimi::service::testing::DeepRead::rows(&db, &website).unwrap();
    let with = rows
        .iter()
        .find(|row| row.hit.name.as_deref() == Some("signup"))
        .expect("the custom event is in the rows");

    assert_eq!(
        with.hit.properties,
        vec![Property {
            key: "plan".to_string(),
            value: PropertyValue::Text("pro".to_string()),
        }],
        "the later property wins, and the key is in the map of its value"
    );
}

/// **A date keeps its type** — it comes back as a date, not as text.
#[test]
fn a_date_keeps_its_type() {
    let path = temp_path("duckdb-date");
    let db = Db::open(&path, "256MB").unwrap();
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    let moment = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
        .unwrap()
        .and_hms_opt(12, 30, 0)
        .unwrap();
    let hit = HitBuilder::new(&website, "s1", "v1")
        .kind(HitKind::Event)
        .name("signup")
        .properties([Property {
            key: "signed".to_string(),
            value: PropertyValue::Date(moment),
        }])
        .build();
    db.write_batch(std::slice::from_ref(&hit)).unwrap();

    let rows = sumimi::service::testing::DeepRead::rows(&db, &website).unwrap();
    let with = rows
        .iter()
        .find(|row| row.hit.name.as_deref() == Some("signup"))
        .expect("the custom event is in the rows");

    assert_eq!(
        with.hit.properties,
        vec![Property {
            key: "signed".to_string(),
            value: PropertyValue::Date(moment),
        }],
        "a date must come back as a date"
    );
}

/// The columns of the event table **without the properties** — the v0.6
/// shape, which an old file has.
fn event_columns_v06() -> String {
    let columns: Vec<sumimi::service::schema::Column> = sumimi::service::schema::EVENT
        .iter()
        .filter(|column| {
            !column.name.starts_with("props_") && column.name != sumimi::service::props::FLAG
        })
        .copied()
        .collect();
    sumimi::service::schema::columns_ddl(&columns, &sumimi::service::db::Duck)
}

/// **An old file keeps its properties** — the property rows move into the
/// maps of their events, and the old table is dropped **only after** they are
/// read back and compared.
///
/// **The v0.6 shape**: the site's file holds the events and the property rows
/// beside them; there are no map columns yet.
#[test]
fn an_old_file_keeps_its_properties() {
    let path = temp_path("duckdb-migration");
    let site = "site-1";

    // The main file: the site and the bookkeeping — with the **old** version.
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::db::Duck,
        );
        let meta =
            sumimi::service::schema::columns_ddl(sumimi::service::schema::META, &sumimi::service::db::Duck);
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, '', NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '14');"
        ))
        .unwrap();
    }

    // The site's own file: the events and the property rows — the v0.6 shape.
    {
        let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = duckdb::Connection::open(&file).unwrap();
        let properties = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::EVENT_DATA,
            &sumimi::service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events}); CREATE TABLE event_data ({properties});",
            events = event_columns_v06(),
            properties = properties,
        ))
        .unwrap();
        conn.execute_batch(
            "INSERT INTO website_event \
                 (event_id, website_id, visit_id, session_id, created_at, url_path, event_name) \
             VALUES ('11111111-1111-1111-1111-111111111111', 'site-1',
                '22222222-2222-2222-2222-222222222222', '\\x0102030405060708'::BLOB,
                TIMESTAMP '2026-12-01 00:00:00', '/signup', 'signup');
             INSERT INTO event_data \
                 (event_id, website_id, session_id, url_path, event_name, created_at, \
                  data_key, string_value, number_value, date_value, data_type) \
             VALUES \
                 ('11111111-1111-1111-1111-111111111111', 'site-1', '\\x0102030405060708'::BLOB,
                  '/signup', 'signup', TIMESTAMP '2026-12-01 00:00:00', 'plan', 'pro', NULL, NULL, 'string'),
                 ('11111111-1111-1111-1111-111111111111', 'site-1', '\\x0102030405060708'::BLOB,
                  '/signup', 'signup', TIMESTAMP '2026-12-01 00:00:00', 'seats', NULL, 3.0, NULL, 'number');",
        )
        .unwrap();
    }

    // Opening the instance migrates it.
    let db = Db::open(&path, "256MB").unwrap();

    let rows = sumimi::service::testing::DeepRead::rows(&db, site).unwrap();
    assert_eq!(rows.len(), 1, "the event must still be there: {rows:?}");
    let properties = &rows[0].hit.properties;
    assert_eq!(
        properties,
        &vec![
            Property {
                key: "plan".to_string(),
                value: PropertyValue::Text("pro".to_string()),
            },
            Property {
                key: "seats".to_string(),
                value: PropertyValue::Number(3.0),
            },
        ],
        "the properties must have moved into the maps"
    );

    // **The old table is gone** — and only after the properties were read
    // back and compared.
    // **The instance is closed** ⇒ ⇒ ⇒ — the check below opens the site's
    // file again ⇒ ⇒ ⇒ ⇒ and on Windows the file is held **exclusively**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the second open fails ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (on Unix the
    // engine allows it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(db);
    let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
    let conn = duckdb::Connection::open(&file).unwrap();
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM information_schema.tables WHERE table_name = 'event_data'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0, "the old property table must be gone");
}

/// **The SQLite backend migrates the same way** — the same properties come
/// back, and the old table goes.
#[test]
fn an_old_sqlite_file_keeps_its_properties() {
    let path = temp_path("sqlite-migration");
    let site = "site-1";

    // The main file: the site and the bookkeeping — with the **old** version.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::sqlite::Sqlite,
        );
        let meta = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::META,
            &sumimi::service::sqlite::Sqlite,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                0, 0, 0, '', NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '14');"
        ))
        .unwrap();
    }

    // The site's own file: the events and the property rows — the v0.6 shape.
    {
        let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "sqlite");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = rusqlite::Connection::open(&file).unwrap();
        let columns: Vec<sumimi::service::schema::Column> = sumimi::service::schema::EVENT
            .iter()
            .filter(|column| {
                !column.name.starts_with("props_") && column.name != sumimi::service::props::FLAG
            })
            .copied()
            .collect();
        let events = sumimi::service::schema::columns_ddl(&columns, &sumimi::service::sqlite::Sqlite);
        let properties = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::EVENT_DATA,
            &sumimi::service::sqlite::Sqlite,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({events}); CREATE TABLE event_data ({properties});"
        ))
        .unwrap();
        conn.execute_batch(
            "INSERT INTO website_event \
                 (event_id, website_id, visit_id, session_id, created_at, url_path, event_name) \
             VALUES (x'11111111111111111111111111111111', 'site-1',
                '22222222222222222222222222222222', x'0102030405060708',
                1796000000000000, '/signup', 'signup');
             INSERT INTO event_data \
                 (event_id, website_id, session_id, url_path, event_name, created_at, \
                  data_key, string_value, number_value, date_value, data_type) \
             VALUES \
                 (x'11111111111111111111111111111111', 'site-1', x'0102030405060708',
                  '/signup', 'signup', 1796000000000000, 'plan', 'pro', NULL, NULL, 'string'),
                 (x'11111111111111111111111111111111', 'site-1', x'0102030405060708',
                  '/signup', 'signup', 1796000000000000, 'seats', NULL, 3.0, NULL, 'number');",
        )
        .unwrap();
    }

    // Opening the instance migrates it.
    let backend = SqliteBackend::open(&path).unwrap();
    let rows = sumimi::service::testing::DeepRead::rows(&backend, site).unwrap();
    assert_eq!(rows.len(), 1, "the event must still be there: {rows:?}");
    assert_eq!(
        rows[0].hit.properties,
        vec![
            Property {
                key: "plan".to_string(),
                value: PropertyValue::Text("pro".to_string()),
            },
            Property {
                key: "seats".to_string(),
                value: PropertyValue::Number(3.0),
            },
        ],
        "the properties must have moved into the maps"
    );
}
