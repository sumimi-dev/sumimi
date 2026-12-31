//! The facet — **the values of an attribute**, and how many records carry
//! each one.
//!
//! ⇒ ⇒ **The tests are the same on every engine** ⇒ ⇒ — the statement is
//! written once and each engine runs it ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The exact numbers are asserted** ⇒ ⇒ — and the exact order too ⇒
//! ⇒ ⇒ — because the biggest group comes first and the rest is by name ⇒ ⇒
//! ⇒.
//!
//! ⇒ ⇒ **The white list is a fence** ⇒ ⇒ — an attribute that is not in it
//! may be filtered but not grouped ⇒ ⇒ ⇒.

use sumimi::service::otel::{self, ExportLogsRequest, OtelQuery};
use sumimi::service::otel_filter::Signal;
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

/// **One record** — the moment, the status code, the route and the event's
/// name.
type Record = (i64, Option<i64>, Option<&'static str>, &'static str);

/// **The records the tests write** — four of them.
///
/// ⇒ ⇒ **The last one has no route** ⇒ ⇒ — and it is not a group of its own
/// ⇒ ⇒ ⇒.
fn records() -> Vec<Record> {
    vec![
        (T0, Some(200), Some("/cart"), "cart.opened"),
        (T0 + SECOND, Some(500), Some("/checkout"), "checkout.finished"),
        (T0 + 2 * SECOND, Some(503), Some("/checkout"), "checkout.finished"),
        (T0 + 3 * SECOND, Some(200), None, "cart.opened"),
    ]
}

/// **The log payload** — one resource, and the records.
fn logs_request(records: &[Record]) -> ExportLogsRequest {
    let records: Vec<serde_json::Value> = records
        .iter()
        .map(|(at, status, route, event)| {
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
                "eventName": event,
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
        format!("otel-facet-{}-{}", std::process::id(), nanos)
    })
}

/// **The query for a facet** — the signal, the attribute and the window.
fn facet(signal: Signal, attribute: &str) -> OtelQuery {
    let mut query = OtelQuery::new(org(), T0, T0 + 10 * SECOND, 60_000_000_000);
    query.facet_signal = Some(signal);
    query.facet_attribute = Some(attribute.to_string());
    query
}

// --------------------------------------------------------------------------------------
// The check — the same one on every engine
// --------------------------------------------------------------------------------------

/// **The facet is the values, and their counts.**
fn the_facet_is_the_values(storage: &dyn Storage) {
    // **A text attribute** ⇒ ⇒ — the biggest group first, and the rest by
    // name ⇒ ⇒ ⇒.
    let values = storage.otel_facet(&facet(Signal::Logs, "http.route")).unwrap();
    let pairs: Vec<(String, i64)> = values
        .iter()
        .map(|value| (value.value.clone(), value.records))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("/checkout".to_string(), 2),
            ("/cart".to_string(), 1),
        ],
        "the two groups, the biggest first"
    );

    // **A number attribute** ⇒ ⇒ — and the number is the same text on every
    // engine ⇒ ⇒ ⇒ — DuckDB says `200.0` and ClickHouse says `200` ⇒ ⇒ ⇒.
    let values = storage
        .otel_facet(&facet(Signal::Logs, "http.status_code"))
        .unwrap();
    let pairs: Vec<(String, i64)> = values
        .iter()
        .map(|value| (value.value.clone(), value.records))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("200".to_string(), 2),
            ("500".to_string(), 1),
            ("503".to_string(), 1),
        ],
        "the three status codes"
    );

    // **The record without a route is not a group** ⇒ ⇒ — it has no value to
    // group by ⇒ ⇒ ⇒.
    let values = storage.otel_facet(&facet(Signal::Logs, "http.route")).unwrap();
    assert!(
        !values.iter().any(|value| value.value.is_empty()),
        "there is no empty group"
    );

    // **The reader's own conditions narrow the facet too** ⇒ ⇒ — the same
    // question as the page of records ⇒ ⇒ ⇒.
    let mut query = facet(Signal::Logs, "http.route");
    query.conditions = sumimi::service::otel_filter::parse("http.status_code >= 500").unwrap();
    let values = storage.otel_facet(&query).unwrap();
    let pairs: Vec<(String, i64)> = values
        .iter()
        .map(|value| (value.value.clone(), value.records))
        .collect();
    assert_eq!(
        pairs,
        vec![("/checkout".to_string(), 2)],
        "only the failures are in the facet"
    );

    // **An attribute nothing carries is no groups** ⇒ ⇒ — and not an error ⇒
    // ⇒ ⇒ — because a column of nothing is a null in every engine ⇒ ⇒ ⇒.
    let values = storage
        .otel_facet(&facet(Signal::Logs, "http.target"))
        .unwrap();
    assert_eq!(values.len(), 0, "no record has that attribute");

    // **The event's name is a field of the record** ⇒ ⇒ — and it is the
    // standard's only clue about how the events are grouped ⇒ ⇒ ⇒ — so it is
    // a group like any other ⇒ ⇒ ⇒.
    let values = storage.otel_facet(&facet(Signal::Logs, "event_name")).unwrap();
    let pairs: Vec<(String, i64)> = values
        .iter()
        .map(|value| (value.value.clone(), value.records))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("cart.opened".to_string(), 2),
            ("checkout.finished".to_string(), 2),
        ],
        "the two events"
    );

    // **The resource's own attributes are the facet's too** ⇒ ⇒ — the
    // service's name is not on the record ⇒ ⇒ ⇒ — it is on the resource ⇒ ⇒
    // ⇒ — and the facet joins the resource's table ⇒ ⇒ ⇒.
    let values = storage
        .otel_facet(&facet(Signal::Logs, "service.name"))
        .unwrap();
    assert_eq!(values.len(), 1, "the one service");
    assert_eq!(values[0].value, "checkout", "the service's name");
    assert_eq!(values[0].records, 4, "and all four records are its");

    // **And the record's own attributes win** ⇒ ⇒ — the record's route is
    // its own ⇒ ⇒ ⇒.
    let values = storage.otel_facet(&facet(Signal::Logs, "http.route")).unwrap();
    assert_eq!(
        values.iter().map(|value| value.value.as_str()).collect::<Vec<_>>(),
        vec!["/checkout", "/cart"],
        "the record's own groups"
    );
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
    let dir =
        std::env::temp_dir().join(format!("sumimi-otel-facet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **The check, on one engine.**
fn check(storage: &dyn Storage) {
    fill(storage);
    the_facet_is_the_values(storage);
}

/// **DuckDB answers the facet.**
#[test]
fn duckdb_answers_the_facet() {
    let dir = temp_dir("duckdb");
    let db = Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();
    check(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **SQLite answers the facet.**
#[test]
fn sqlite_answers_the_facet() {
    let dir = temp_dir("sqlite");
    let backend = SqliteBackend::open(&dir.join("sumimi.sqlite")).unwrap();
    check(&backend);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **PostgreSQL answers the facet** — when the server is there.
#[test]
fn postgres_answers_the_facet() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
    check(&backend);
}

/// **ClickHouse answers the facet** — when the server is there.
#[test]
fn clickhouse_answers_the_facet() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!("sumimi-otel-facet-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_otel_facet",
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

/// **The endpoint answers the facet** — and the white list is a fence.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_answers_the_facet() {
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
    // **The writer stops when the test ends** ⇒ ⇒ — and it stops when the
    // test *fails* too ⇒ ⇒ ⇒ — because a test that hangs is a test that
    // says nothing ⇒ ⇒ ⇒.
    let _guard = WriterGuard(writer.clone());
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

    // **The facet of an attribute** ⇒ ⇒ — the values and their counts ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/facet?signal=logs&attribute=http.route&startAt={start}&endAt={end}"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["attribute"], serde_json::json!("http.route"));
    assert_eq!(answer["signal"], serde_json::json!("logs"));
    let values = answer["values"].as_array().unwrap();
    assert_eq!(values.len(), 2, "the two groups");
    assert_eq!(values[0]["value"], serde_json::json!("/checkout"));
    assert_eq!(values[0]["records"], serde_json::json!(2));
    assert_eq!(values[1]["value"], serde_json::json!("/cart"));
    assert_eq!(values[1]["records"], serde_json::json!(1));

    // **An attribute that is not in the white list** ⇒ ⇒ — it may be
    // filtered, but not grouped ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/facet?signal=logs&attribute=my.own.thing&startAt={start}&endAt={end}"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "the attribute is not one that may be grouped by"
    );

    writer.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// **The writer stops when the guard is dropped** ⇒ ⇒ — and the guard is
/// dropped when the test ends, or when it fails ⇒ ⇒ ⇒.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}
