//! The comparison — **two windows, and the difference**.
//!
//! ⇒ ⇒ **The question** ⇒ ⇒ — "what did this window have that the last one
//! did not" ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The exact numbers are asserted** ⇒ ⇒ — and the order too ⇒ ⇒ ⇒ —
//! because the biggest rise comes first ⇒ ⇒ ⇒.

use sumimi::service::otel::{self, ExportLogsRequest};
use sumimi::service::storage::Storage;

/// **The moment the data is at** — nanoseconds.
const T0: i64 = 1_794_000_000_000_000_000;

/// **A second** — the records are a second apart.
const SECOND: i64 = 1_000_000_000;

/// **One record** — the moment and the route.
type Record = (i64, &'static str);

/// **The records of the two windows** — the first ten seconds and the ten
/// seconds before them.
///
/// ⇒ ⇒ **The routes are not the same** ⇒ ⇒ — /pay is only in the window
/// before ⇒ ⇒ ⇒ — and /checkout is only in this one ⇒ ⇒ ⇒ — so the
/// comparison has a value that rose, one that fell and one that stayed the
/// same ⇒ ⇒ ⇒.
fn records() -> Vec<Record> {
    vec![
        (T0 - 10 * SECOND, "/cart"),
        (T0 - 9 * SECOND, "/pay"),
        (T0 - 8 * SECOND, "/pay"),
        (T0 - 7 * SECOND, "/pay"),
        (T0 - 6 * SECOND, "/cart"),
        (T0, "/cart"),
        (T0 + SECOND, "/cart"),
        (T0 + 2 * SECOND, "/checkout"),
    ]
}

/// **The log payload** — one resource, and the records.
fn logs_request(records: &[Record]) -> ExportLogsRequest {
    let records: Vec<serde_json::Value> = records
        .iter()
        .map(|(at, route)| {
            serde_json::json!({
                "timeUnixNano": at.to_string(),
                "severityNumber": 9,
                "severityText": "INFO",
                "body": {"stringValue": "a record"},
                "attributes": [
                    {"key": "http.route", "value": {"stringValue": route}},
                ],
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

/// **The endpoint answers the comparison** — two windows, and the change.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_answers_the_comparison() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = std::env::temp_dir().join(format!("sumimi-otel-compare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(sumimi::service::pool::Db::open(&path, "256MB").unwrap());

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

    // **The window** — the first ten seconds, in milliseconds.
    let start = T0 / 1_000_000;
    let end = (T0 + 10 * SECOND) / 1_000_000;

    let request = Request::builder()
        .uri(format!(
            "/api/otel/compare?signal=logs&attribute=http.route&startAt={start}&endAt={end}"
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

    // **The window before is the one just before** ⇒ ⇒ — just as long ⇒ ⇒ ⇒.
    let span = (T0 + 10 * SECOND) - T0;
    assert_eq!(
        answer["compare"]["start"].as_str().unwrap(),
        (T0 - span).to_string(),
        "the window before starts just before"
    );
    assert_eq!(
        answer["compare"]["end"].as_str().unwrap(),
        T0.to_string(),
        "and it ends where this one starts"
    );

    // **The three values** ⇒ ⇒ — the rise first, the flat one after it, and
    // the fall last ⇒ ⇒ ⇒.
    let values = answer["values"].as_array().unwrap();
    assert_eq!(values.len(), 3, "the three routes");
    assert_eq!(values[0]["value"], serde_json::json!("/checkout"));
    assert_eq!(values[0]["now"], serde_json::json!(1));
    assert_eq!(values[0]["before"], serde_json::json!(0));
    assert_eq!(values[0]["change"], serde_json::json!(1));
    assert_eq!(values[1]["value"], serde_json::json!("/cart"));
    assert_eq!(values[1]["now"], serde_json::json!(2));
    assert_eq!(values[1]["before"], serde_json::json!(2));
    assert_eq!(values[1]["change"], serde_json::json!(0));
    assert_eq!(values[2]["value"], serde_json::json!("/pay"));
    assert_eq!(values[2]["now"], serde_json::json!(0));
    assert_eq!(values[2]["before"], serde_json::json!(3));
    assert_eq!(values[2]["change"], serde_json::json!(-3));

    // **The reader may name the other window** ⇒ ⇒ — and it is asked for ⇒
    // ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/compare?signal=logs&attribute=http.route&startAt={start}&endAt={end}\
             &compareStartAt={}&compareEndAt={}",
            (T0 - 10 * SECOND) / 1_000_000,
            T0 / 1_000_000,
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        answer["compare"]["start"].as_str().unwrap(),
        (T0 - 10 * SECOND).to_string(),
        "the window the reader named"
    );
    let values = answer["values"].as_array().unwrap();
    assert_eq!(values.len(), 3, "the three routes");
    assert_eq!(values[2]["value"], serde_json::json!("/pay"));
    assert_eq!(values[2]["change"], serde_json::json!(-3), "and the same change");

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
