//! The filter language — **the reader's own conditions**.
//!
//! ⇒ ⇒ **The tests are the same on every engine** ⇒ ⇒ — the statement is
//! written once and each engine runs it ⇒ ⇒ ⇒ — so a filter that works on
//! one engine and not on another is caught here ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The exact numbers are asserted** ⇒ ⇒ — a filter that keeps one
//! record too many is a filter that does not work ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The teeth** ⇒ ⇒ — the record that has no such attribute must not
//! come back for `!=` ⇒ ⇒ ⇒ — because a missing attribute is not a value
//! that differs ⇒ ⇒ ⇒.

use sumimi::service::otel::{self, ExportLogsRequest, OtelQuery};
use sumimi::service::pool::Db;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::Storage;

/// **The moment the data is at** — nanoseconds.
const T0: i64 = 1_794_000_000_000_000_000;

/// **A second** — the records are a second apart.
const SECOND: i64 = 1_000_000_000;

// --------------------------------------------------------------------------------------
// The data
// --------------------------------------------------------------------------------------

/// **One record** — the moment, the status code and the route.
type Record = (i64, Option<i64>, Option<&'static str>);

/// **The records the tests write** — four of them.
///
/// ⇒ ⇒ **The last one has no route** ⇒ ⇒ — and that is the one the `!=`
/// must not bring back ⇒ ⇒ ⇒.
fn records() -> Vec<Record> {
    vec![
        (T0, Some(200), Some("/cart")),
        (T0 + SECOND, Some(500), Some("/checkout")),
        (T0 + 2 * SECOND, Some(503), Some("/checkout")),
        (T0 + 3 * SECOND, Some(200), None),
    ]
}

/// **The log payload** — one resource, and the records.
fn logs_request(records: &[Record]) -> ExportLogsRequest {
    let records: Vec<serde_json::Value> = records
        .iter()
        .map(|(at, status, route)| {
            let mut attributes: Vec<serde_json::Value> = Vec::new();
            if let Some(status) = status {
                attributes.push(serde_json::json!({
                    "key": "http.status_code",
                    "value": {"intValue": status.to_string()},
                }));
            }
            if let Some(route) = route {
                attributes.push(serde_json::json!({
                    "key": "http.route",
                    "value": {"stringValue": route},
                }));
            }
            serde_json::json!({
                "timeUnixNano": at.to_string(),
                "severityNumber": 9,
                "severityText": "INFO",
                "body": {"stringValue": "a record"},
                "eventName": "checkout.finished",
                "attributes": attributes,
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "resourceLogs": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": "checkout"}},
                ],
            },
            "scopeLogs": [{"scope": {"name": "sumimi"}, "logRecords": records}],
        }],
    }))
    .unwrap()
}

/// **The org the tests write into** — and it is the one the queries ask for.
fn org() -> &'static str {
    static ORG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ORG.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or(0);
        format!("otel-filter-{}-{}", std::process::id(), nanos)
    })
}

/// **The window the tests ask for** — the first ten seconds.
fn window() -> OtelQuery {
    OtelQuery::new(org(), T0, T0 + 10 * SECOND, 60_000_000_000)
}

/// **The query with a filter** — the reader's own words.
fn with_filter(text: &str) -> OtelQuery {
    let mut query = window();
    query.conditions = sumimi::service::otel_filter::parse(text).unwrap();
    query
}

// --------------------------------------------------------------------------------------
// The check — the same one on every engine
// --------------------------------------------------------------------------------------

/// **The filter keeps the rest out.**
fn the_filter_keeps_the_rest_out(storage: &dyn Storage) {
    // **A number, compared** ⇒ ⇒ — the two records with a status of five
    // hundred or more ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.status_code >= 500")).unwrap();
    assert_eq!(logs.len(), 2, "the two records that failed");
    for log in &logs {
        let code = log
            .attributes
            .number
            .get("http.status_code")
            .copied()
            .unwrap_or_default();
        assert!(code >= 500.0, "the record is one of the two: {code}");
    }

    // **A number, equal** ⇒ ⇒ — the two records with a status of two hundred
    // ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.status_code = 200")).unwrap();
    assert_eq!(logs.len(), 2, "the two records that were fine");

    // **A text, equal** ⇒ ⇒ — the two records of the checkout ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.route = /checkout")).unwrap();
    assert_eq!(logs.len(), 2, "the two records of the checkout");

    // **A text, searched in** ⇒ ⇒ — the same two ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.route ~ check")).unwrap();
    assert_eq!(logs.len(), 2, "the two records whose route has the text in it");

    // **A text, not equal** ⇒ ⇒ — **one record only** ⇒ ⇒ ⇒ — the record
    // that has no route at all is not a record whose route differs ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.route != /checkout")).unwrap();
    assert_eq!(
        logs.len(),
        1,
        "the record that has a route, and it is not the checkout"
    );

    // **Two conditions** ⇒ ⇒ — the intersection ⇒ ⇒ ⇒.
    let logs = storage
        .otel_log_page(&with_filter("http.status_code >= 500 and http.route = /checkout"))
        .unwrap();
    assert_eq!(logs.len(), 2, "the two records that are both");

    let logs = storage
        .otel_log_page(&with_filter("http.status_code >= 500 and http.route = /cart"))
        .unwrap();
    assert_eq!(logs.len(), 0, "no record is both a failure and the cart");

    // **Nothing matches** ⇒ ⇒ — an empty answer is an answer ⇒ ⇒ ⇒.
    let logs = storage.otel_log_page(&with_filter("http.status_code > 1000")).unwrap();
    assert_eq!(logs.len(), 0, "no record has that status");

    // **The event's name is a field of the record** ⇒ ⇒ — and the filter
    // reads it like a column ⇒ ⇒ ⇒ — and not out of the maps ⇒ ⇒ ⇒.
    let logs = storage
        .otel_log_page(&with_filter("event_name = checkout.finished"))
        .unwrap();
    assert_eq!(logs.len(), 4, "all four records are that event");
    let logs = storage
        .otel_log_page(&with_filter("event_name = something.else"))
        .unwrap();
    assert_eq!(logs.len(), 0, "no record is that event");

    // **The filter does not change the other conditions** ⇒ ⇒ — the window
    // is still the window ⇒ ⇒ ⇒.
    let mut query = with_filter("http.status_code >= 500");
    query.start_nanos = T0 + 2 * SECOND;
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 1, "the window is still the window");
}

/// **The records are written** — into the org the queries ask for.
fn fill(storage: &dyn Storage) {
    let request = logs_request(&records());
    let (resources, logs) = otel::logs_of(&request).unwrap();
    storage
        .write_otel(org(), &resources, &logs, &[], &[], &[])
        .unwrap();
}

/// **A temporary directory** — each backend has a file of its own in it.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-otel-filter-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **The check, on one engine.**
fn check(storage: &dyn Storage) {
    fill(storage);
    the_filter_keeps_the_rest_out(storage);
}

/// **DuckDB filters the records.**
#[test]
fn duckdb_filters_the_records() {
    let dir = temp_dir("duckdb");
    let db = Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();
    check(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **SQLite filters the records.**
#[test]
fn sqlite_filters_the_records() {
    let dir = temp_dir("sqlite");
    let backend = SqliteBackend::open(&dir.join("sumimi.sqlite")).unwrap();
    check(&backend);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **PostgreSQL filters the records** — when the server is there.
#[test]
fn postgres_filters_the_records() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
    check(&backend);
}

/// **ClickHouse filters the records** — when the server is there.
#[test]
fn clickhouse_filters_the_records() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!("sumimi-otel-filter-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_otel_filter",
        &dir,
        None,
        None,
    )
    .unwrap();
    check(&backend);
}

// --------------------------------------------------------------------------------------
// The endpoint
// --------------------------------------------------------------------------------------

/// **The endpoint takes the filter** — and says what is wrong with it when
/// it cannot be read.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_takes_the_filter() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = temp_dir("api");
    let path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(Db::open(&path, "256MB").unwrap());

    let mut config = sumimi::service::config::Config::from_env_and_flags(
        sumimi::service::config::Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();

    let (writer, _handle) = sumimi::service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    let org = sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin")
        .unwrap();

    let request = logs_request(&records());
    let (resources, logs) = otel::logs_of(&request).unwrap();
    db.write_otel(&org, &resources, &logs, &[], &[], &[]).unwrap();

    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    let start = T0 / 1_000_000;
    let end = (T0 + 10 * SECOND) / 1_000_000;

    // **The filter narrows the list** ⇒ ⇒ — two records are failures ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/logs?startAt={start}&endAt={end}&filter=http.status_code%20%3E%3D%20500"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["logs"].as_array().unwrap().len(), 2, "the two failures");

    // **A filter that cannot be read is the reader's mistake** ⇒ ⇒ — and
    // the answer says so ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/logs?startAt={start}&endAt={end}&filter=http.status_code%20%3E%3E%20500"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "the filter cannot be read"
    );
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let message = answer["error"].as_str().unwrap_or_default();
    assert!(message.contains("filter"), "the answer says what is wrong: {message}");

    writer.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
