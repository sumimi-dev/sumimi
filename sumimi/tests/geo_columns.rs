//! **The geography's columns are renamed, and the subdivision holds a code.**
//!
//! **v16 → v17**: the column that held the two-letter code was `country` and
//! is `region` now; the column that held the subdivision's *name* was `region`
//! and is `subdivision` now, and it holds the subdivision's **code**.
//!
//! The columns keep their places (the field ids do not move), and the old
//! values are dropped — a name is not a code.

use std::path::PathBuf;

use sumimi::service::pool::Db;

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
    sumimi::service::schema::columns_ddl(sumimi::service::schema::EVENT, &sumimi::service::db::Duck)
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
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::db::Duck,
        )
        .replace("region_header VARCHAR", "country_header VARCHAR");
        let meta = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::META,
            &sumimi::service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, 'CF-IPCountry', NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '16');"
        ))
        .unwrap();
    }

    // The site's own file: the events — the **v16** shape, with the old
    // columns.
    {
        let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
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
    let db = Db::open(&path, "256MB").unwrap();
    // **The instance is closed** ⇒ ⇒ ⇒ — the checks below open the file
    // again ⇒ ⇒ ⇒ ⇒ and on Windows the file is held **exclusively** ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the second open fails ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (on Unix
    // the engine allows it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(db);

    // The columns are renamed.
    let file = sumimi::service::db::site_path(&path,sumimi::service::db::NO_ORG, site, "duckdb");
    let columns = column_types(&file, "website_event");
    let names: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        !names.contains(&"country"),
        "the old column must be gone: {names:?}"
    );

    // **The columns keep their places** — the columns after them do not move.
    for name in ["region", "subdivision"] {
        let position = names.iter().position(|other| *other == name).unwrap();
        let expected = sumimi::service::schema::EVENT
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
        let website = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::WEBSITE,
            &sumimi::service::db::Duck,
        )
        .replace("region_header VARCHAR", "country_header VARCHAR");
        let meta = sumimi::service::schema::columns_ddl(
            sumimi::service::schema::META,
            &sumimi::service::db::Duck,
        );
        conn.execute_batch(&format!(
            "CREATE TABLE website ({website}); CREATE TABLE meta ({meta});
             INSERT INTO website VALUES ('{site}', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, 'CF-IPCountry', NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '16');"
        ))
        .unwrap();
    }

    let db = Db::open(&path, "256MB").unwrap();
    // **The instance is closed** ⇒ ⇒ ⇒ — the checks below open the file
    // again ⇒ ⇒ ⇒ ⇒ and on Windows the file is held **exclusively** ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the second open fails ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (on Unix
    // the engine allows it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(db);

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

/// **The Umami name for the region report is answered too.**
///
/// The dashboard and the official Umami dashboard both ask for a country
/// breakdown; our vocabulary calls the column `region`. **Both names must
/// answer**, with the same numbers — otherwise the official dashboard's
/// country panel is a 404 and the Umami v2 API is not unchanged after all.
#[tokio::test]
async fn the_umami_name_answers_the_same_report() {
    let db_path = temp_path("umami-name");
    let db = std::sync::Arc::new(Db::open(&db_path, "256MB").unwrap());

    // **A website to report on** — the report is asked for by its id, and the
    // site has to be there (the routes that take a website ask first whether
    // the caller may see it).
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header)
             VALUES ('w1', 'Example', 'example.com', now(), now(), 0, NULL)",
            [],
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .unwrap();
    db.ensure_site("w1").unwrap();

    let (writer, _handle) = sumimi::service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    // The writer owns a blocking thread: without the guard the runtime never
    // finishes and the test binary hangs instead of failing.
    struct WriterGuard(sumimi::service::writer::Writer);
    impl Drop for WriterGuard {
        fn drop(&mut self) {
            self.0.shutdown();
        }
    }
    let _guard = WriterGuard(writer.clone());

    let mut config = sumimi::service::config::Config::from_env_and_flags(
        sumimi::service::config::Paths::new(
            Some(db_path.parent().unwrap().to_path_buf()),
            Some(db_path.clone()),
            "duckdb",
        ),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    // **The instance's org** — the same one the server makes on the first run.
    sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin").unwrap();
    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance,
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    use axum::body::Body;
    use axum::http::StatusCode;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let get = |uri: String| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let request = axum::http::Request::builder()
                .uri(uri)
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            )
        }
    };

    let (regions_status, regions) =
        get("/api/websites/w1/stats/regions".to_string()).await;
    let (countries_status, countries) =
        get("/api/websites/w1/stats/countries".to_string()).await;

    assert_eq!(
        regions_status,
        StatusCode::OK,
        "the region report must answer"
    );
    assert_eq!(
        countries_status,
        StatusCode::OK,
        "the Umami name must answer too — the official dashboard asks for it"
    );
    assert_eq!(
        regions, countries,
        "the two names must be the same report"
    );
}
