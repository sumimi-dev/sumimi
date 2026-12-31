//! The exemplars — **the traces a metric point stands for**.
//!
//! ⇒ ⇒ **They are a list** ⇒ ⇒ — and not the text they are kept in ⇒ ⇒
//! ⇒ — because the reader is a browser and not a parser of JSON in a string
//! ⇒ ⇒ ⇒.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use sumimi::service::otel::{self, ExportMetricsRequest};
use sumimi::service::storage::Storage;

/// **The moment the data is at** — nanoseconds.
const T0: i64 = 1_794_000_000_000_000_000;

/// **The metric's own facts** ⇒ ⇒ — the description, the temporality, the
/// window, the scale, the quantiles and the exemplars ⇒ ⇒ ⇒.
fn facts_request(service: &'static str, at: i64) -> ExportMetricsRequest {
    serde_json::from_value(serde_json::json!({
        "resourceMetrics": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": service}},
                    {"key": "host.name", "value": {"stringValue": "node-3"}},
                ],
            },
            "scopeMetrics": [{
                "scope": {"name": "sumimi"},
                "metrics": [
                    {
                        "name": "checkout.server.duration",
                        "description": "The time the server took.",
                        "unit": "ms",
                        "histogram": {
                            "aggregationTemporality": 2,
                            "dataPoints": [{
                                "timeUnixNano": at.to_string(),
                                "count": "4",
                                "sum": 12.5,
                                "min": 1.0,
                                "max": 4.0,
                                "bucketCounts": ["1", "2", "1"],
                                "explicitBounds": [5, 10],
                                "exemplars": [{
                                    "filteredAttributes": [
                                        {"key": "http.route", "value": {"stringValue": "/checkout"}}
                                    ],
                                    "timeUnixNano": at.to_string(),
                                    "asDouble": 4.0,
                                    "spanId": "0000000000000001",
                                    "traceId": "00000000000000000000000000000001",
                                }],
                            }],
                        },
                    },
                ],
            }],
        }]
    }))
    .unwrap()
}

/// **The endpoint gives the exemplars as a list** — and the list names the
/// traces.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_gives_the_exemplars() {
    let dir = std::env::temp_dir().join(format!("sumimi-otel-exemplars-{}", std::process::id()));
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

    let request = facts_request("checkout", T0);
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    db.write_otel(&org, &resources, &[], &metrics, &[], &[]).unwrap();

    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    let request = Request::builder()
        .uri("/api/otel/metrics?name=checkout.server.duration")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let metrics = answer["metrics"].as_array().unwrap();
    assert_eq!(metrics.len(), 1, "the one point");
    // **The exemplars are a list** ⇒ ⇒ — and the trace is in it ⇒ ⇒ ⇒.
    let exemplars = metrics[0]["exemplars"].as_array().unwrap();
    assert_eq!(exemplars.len(), 1, "the one exemplar");
    assert_eq!(
        exemplars[0]["trace_id"],
        serde_json::json!("00000000000000000000000000000001"),
        "and it names its trace"
    );
    assert_eq!(
        exemplars[0]["span_id"],
        serde_json::json!("0000000000000001"),
        "and the span it stands for"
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
