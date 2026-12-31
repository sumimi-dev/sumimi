//! The trace search — **the chains of a window**, without knowing the id.
//!
//! ⇒ ⇒ **The exact numbers are asserted** ⇒ ⇒ — the chains, their names,
//! their spans and their failures ⇒ ⇒ ⇒.

use sumimi::service::otel::{self, ExportTracesRequest};
use sumimi::service::storage::Storage;

/// **The moment the data is at** — nanoseconds.
const T0: i64 = 1_794_000_000_000_000_000;

/// **A second** — the spans are a second apart.
const SECOND: i64 = 1_000_000_000;

/// **One span** — the trace, the span, the parent, the name and the status.
type Span = (&'static str, &'static str, &'static str, &'static str, i64);

/// **The chains the tests write** — two of them, in two services.
///
/// ⇒ ⇒ **One of them failed** ⇒ ⇒ — a span with the error status ⇒ ⇒ ⇒ —
/// and one of them has a child span ⇒ ⇒ ⇒ — so the chain has two spans and
/// the root's name is the name of the chain ⇒ ⇒ ⇒.
fn spans() -> Vec<(&'static str, Vec<Span>)> {
    vec![
        (
            "checkout",
            vec![
                (
                    "00000000000000000000000000000001",
                    "0000000000000001",
                    "",
                    "POST /checkout",
                    2,
                ),
                (
                    "00000000000000000000000000000001",
                    "0000000000000002",
                    "0000000000000001",
                    "SELECT cart",
                    1,
                ),
            ],
        ),
        (
            "basket",
            vec![(
                "00000000000000000000000000000002",
                "0000000000000003",
                "",
                "POST /basket",
                2,
            )],
        ),
    ]
}

/// **The traces payload** — the resources, and the spans of each.
fn traces_request(groups: &[(&'static str, Vec<Span>)]) -> ExportTracesRequest {
    traces_request_with_environment(groups, true)
}

/// **The traces payload** — the resources, and the spans of each — and the
/// resources that say which environment they are in, or not.
///
/// **Not every resource has an environment** ⇒ ⇒ — the attribute is the
/// producer's, and a producer may not have one ⇒ ⇒ ⇒ — so the query has to
/// answer for the ones that do not ⇒ ⇒ ⇒.
fn traces_request_with_environment(
    groups: &[(&'static str, Vec<Span>)],
    with_environment: bool,
) -> ExportTracesRequest {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(service, spans)| {
            let spans: Vec<serde_json::Value> = spans
                .iter()
                .map(|(trace, span, parent, name, status)| {
                    serde_json::json!({
                        "traceId": trace,
                        "spanId": span,
                        "parentSpanId": parent,
                        "name": name,
                        "kind": 2,
                        "startTimeUnixNano": (T0 + SECOND).to_string(),
                        "endTimeUnixNano": (T0 + 2 * SECOND).to_string(),
                        "status": {"code": status},
                    })
                })
                .collect();
            let mut attributes = vec![serde_json::json!({
                "key": "service.name",
                "value": {"stringValue": service},
            })];
            if with_environment {
                attributes.push(serde_json::json!({
                    "key": "deployment.environment",
                    "value": {"stringValue": "production"},
                }));
            }
            serde_json::json!({
                "resource": {
                    "attributes": attributes,
                },
                "scopeSpans": [{"scope": {"name": "sumimi"}, "spans": spans}],
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({ "resourceSpans": groups })).unwrap()
}

/// **The chains, on one engine** — the same check on all four.
fn the_chains_are_the_chains(storage: &dyn Storage) {
    let request = traces_request(&spans());
    let (resources, spans) = otel::spans_of(&request).unwrap();
    storage
        .write_otel(org(), &resources, &[], &[], &spans, &[])
        .unwrap();

    let query = sumimi::service::otel::OtelQuery::new(
        org(),
        T0 - SECOND,
        T0 + 10 * SECOND,
        60_000_000_000,
    );
    let chains = storage.otel_traces(&query).unwrap();
    assert_eq!(chains.len(), 2, "the two chains");

    let chain = chains
        .iter()
        .find(|chain| chain.trace_id == "00000000000000000000000000000001")
        .expect("the chain of the checkout");
    assert_eq!(chain.name, "POST /checkout", "the root span's name");
    assert_eq!(chain.service, "checkout", "the cluster's service");
    assert_eq!(chain.environment, "production", "the cluster's environment");
    assert_eq!(chain.spans, 2, "the two spans");
    assert_eq!(chain.errors, 1, "the one failure");

    // **The cluster narrows the search** ⇒ ⇒ — the service is the entity the
    // reader is looking at ⇒ ⇒ ⇒.
    let mut query = sumimi::service::otel::OtelQuery::new(
        org(),
        T0 - SECOND,
        T0 + 10 * SECOND,
        60_000_000_000,
    );
    query.cluster_service = Some("basket".to_string());
    let chains = storage.otel_traces(&query).unwrap();
    assert_eq!(chains.len(), 1, "the one chain of that service");
    assert_eq!(chains[0].service, "basket");
}

/// **A resource without an environment** — the chains are still the chains.
///
/// **Not every producer says which environment it is in** ⇒ ⇒ — the
/// attribute is the producer's ⇒ ⇒ ⇒ — so the query has to answer for the
/// ones that do not ⇒ ⇒ ⇒ — and the answer is the empty text ⇒ ⇒ ⇒ (the
/// same as the other engines say) ⇒ ⇒ ⇒.
fn a_chain_without_an_environment_is_still_a_chain(storage: &dyn Storage) {
    let org = org_without_environment();
    let request = traces_request_with_environment(&spans(), false);
    let (resources, spans) = otel::spans_of(&request).unwrap();
    storage
        .write_otel(org, &resources, &[], &[], &spans, &[])
        .unwrap();

    let query =
        sumimi::service::otel::OtelQuery::new(org, T0 - SECOND, T0 + 10 * SECOND, 60_000_000_000);
    let chains = storage.otel_traces(&query).unwrap();
    assert_eq!(chains.len(), 2, "the two chains");
    let chain = chains
        .iter()
        .find(|chain| chain.trace_id == "00000000000000000000000000000001")
        .expect("the chain of the checkout");
    assert_eq!(chain.service, "checkout", "the cluster's service");
    assert_eq!(chain.environment, "", "and no environment at all");
    assert_eq!(chain.spans, 2, "the two spans");
}

/// **The org the tests write into** — and it is the one the queries ask for.
fn org() -> &'static str {
    static ORG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ORG.get_or_init(|| new_org("chains"))
}

/// **Another org** — the tests that write different rows need an org of their
/// own, or the rows of the two add up.
fn org_without_environment() -> &'static str {
    static ORG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ORG.get_or_init(|| new_org("noenv"))
}

/// **An org of this process** — its name says what is written into it.
fn new_org(name: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or(0);
    format!("otel-traces-{name}-{}-{}", std::process::id(), nanos)
}

/// **A temporary directory** — each backend has a file of its own in it.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("sumimi-otel-traces-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **DuckDB finds the chains.**
#[test]
fn duckdb_finds_the_chains() {
    let dir = temp_dir("duckdb");
    let db = sumimi::service::pool::Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();
    the_chains_are_the_chains(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **SQLite finds the chains.**
#[test]
fn sqlite_finds_the_chains() {
    let dir = temp_dir("sqlite");
    let backend = sumimi::service::sqlite::SqliteBackend::open(&dir.join("sumimi.sqlite")).unwrap();
    the_chains_are_the_chains(&backend);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **PostgreSQL finds the chains** — when the server is there.
#[test]
fn postgres_finds_the_chains() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
    the_chains_are_the_chains(&backend);
}

/// **ClickHouse finds the chains** — when the server is there.
#[test]
fn clickhouse_finds_the_chains() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!("sumimi-otel-traces-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_otel_traces",
        &dir,
        None,
        None,
    )
    .unwrap();
    the_chains_are_the_chains(&backend);
}

/// **DuckDB finds the chains of a resource without an environment.**
#[test]
fn duckdb_finds_the_chains_without_an_environment() {
    let dir = temp_dir("duckdb-noenv");
    let db = sumimi::service::pool::Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();
    a_chain_without_an_environment_is_still_a_chain(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **SQLite finds the chains of a resource without an environment.**
#[test]
fn sqlite_finds_the_chains_without_an_environment() {
    let dir = temp_dir("sqlite-noenv");
    let backend = sumimi::service::sqlite::SqliteBackend::open(&dir.join("sumimi.sqlite")).unwrap();
    a_chain_without_an_environment_is_still_a_chain(&backend);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **PostgreSQL finds them too** — when the server is there.
#[test]
fn postgres_finds_the_chains_without_an_environment() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
    a_chain_without_an_environment_is_still_a_chain(&backend);
}

/// **ClickHouse finds them too** — when the server is there.
#[test]
fn clickhouse_finds_the_chains_without_an_environment() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!(
        "sumimi-otel-traces-ch-noenv-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_otel_traces",
        &dir,
        None,
        None,
    )
    .unwrap();
    a_chain_without_an_environment_is_still_a_chain(&backend);
}

/// **The endpoint finds the chains** — and the cluster narrows them.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_finds_the_chains() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = std::env::temp_dir().join(format!("sumimi-otel-traces-{}", std::process::id()));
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

    let request = traces_request(&spans());
    let (resources, spans) = otel::spans_of(&request).unwrap();
    db.write_otel(&org, &resources, &[], &[], &spans, &[]).unwrap();

    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    let start = (T0 - SECOND) / 1_000_000;
    let end = (T0 + 10 * SECOND) / 1_000_000;

    // **The chains** ⇒ ⇒ — two of them ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!("/api/otel/traces?startAt={start}&endAt={end}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let traces = answer["traces"].as_array().unwrap();
    assert_eq!(traces.len(), 2, "the two chains");

    // **The chain with two spans** ⇒ ⇒ — its name is the root span's name ⇒
    // ⇒ ⇒ — and it has one failure ⇒ ⇒ ⇒.
    let chain = traces
        .iter()
        .find(|trace| trace["trace_id"] == serde_json::json!("00000000000000000000000000000001"))
        .expect("the chain of the checkout");
    assert_eq!(chain["name"], serde_json::json!("POST /checkout"));
    assert_eq!(chain["service"], serde_json::json!("checkout"));
    assert_eq!(chain["environment"], serde_json::json!("production"));
    assert_eq!(chain["spans"], serde_json::json!(2), "the two spans");
    assert_eq!(chain["errors"], serde_json::json!(1), "the one failure");

    // **The other chain** ⇒ ⇒ — one span, and it failed too ⇒ ⇒ ⇒.
    let chain = traces
        .iter()
        .find(|trace| trace["trace_id"] == serde_json::json!("00000000000000000000000000000002"))
        .expect("the chain of the basket");
    assert_eq!(chain["name"], serde_json::json!("POST /basket"));
    assert_eq!(chain["service"], serde_json::json!("basket"));
    assert_eq!(chain["spans"], serde_json::json!(1));
    assert_eq!(chain["errors"], serde_json::json!(1));

    // **The cluster narrows the search** ⇒ ⇒ — the service is the entity the
    // reader is looking at ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/traces?startAt={start}&endAt={end}&service=checkout"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let traces = answer["traces"].as_array().unwrap();
    assert_eq!(traces.len(), 1, "the one chain of that service");
    assert_eq!(traces[0]["service"], serde_json::json!("checkout"));

    // **And the environment** ⇒ ⇒ — the other half of the cluster ⇒ ⇒ ⇒.
    let request = Request::builder()
        .uri(format!(
            "/api/otel/traces?startAt={start}&endAt={end}&environment=staging"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        answer["traces"].as_array().unwrap().len(),
        0,
        "no chain was taken in that environment"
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
