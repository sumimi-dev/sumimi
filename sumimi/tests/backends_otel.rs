//! The four engines must answer the same questions about the **telemetry**.
//!
//! The web's numbers are compared in `backends_agree` and `backends_surface`.
//! This one compares the OpenTelemetry family: the resources, the logs, the
//! metrics, the spans and the profiles — written into the four engines, read
//! back through the thirteen readers, and compared as text.
//!
//! **Why this face and not another** ⇒ ⇒ ⇒ the telemetry has its own eight
//! tables and its own thirteen readers ⇒ ⇒ ⇒ and each of them is a place
//! where an engine can spell something its own way ⇒ ⇒ ⇒ ⇒ — a moment in
//! nanoseconds, a map of attributes, a count of the different values ⇒ ⇒ ⇒ ⇒.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::otel::{
    Attributes, OtelLog, OtelMetric, OtelProfile, OtelQuery, OtelResource, OtelSpan,
};
use sumimi::service::otel_filter::Signal;
use sumimi::service::pool::Db;
use sumimi::service::postgres::PostgresBackend;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::Storage;

/// The org the telemetry belongs to.
const ORG: &str = "otel-org";

/// The moments — nanoseconds, over the wire, as text.
///
/// **They are fixed** ⇒ ⇒ ⇒ — so the rows are the same rows on every machine
/// ⇒ ⇒ ⇒ ⇒.
fn at(seconds: i64) -> i64 {
    seconds * 1_000_000_000
}

/// The window the questions are asked over.
fn window() -> (i64, i64) {
    (at(1_700_000_000), at(1_700_003_600))
}

/// A temporary directory that cleans itself up.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-otel-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Temp(directory)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The attributes of a record — a text and a number.
fn attributes(route: &str, status: i64) -> Attributes {
    let mut string = BTreeMap::new();
    string.insert("http.route".to_string(), route.to_string());
    string.insert("http.method".to_string(), "POST".to_string());
    let mut number = BTreeMap::new();
    number.insert("http.status_code".to_string(), status as f64);
    Attributes {
        string,
        number,
        date: BTreeMap::new(),
    }
}

/// **The five families** — the resources, the logs, the metrics, the spans
/// and the profiles.
type Telemetry = (
    Vec<OtelResource>,
    Vec<OtelLog>,
    Vec<OtelMetric>,
    Vec<OtelSpan>,
    Vec<OtelProfile>,
);

/// The telemetry every engine is given.
///
/// **Two resources, three logs, two metrics, two spans and a profile** ⇒ ⇒ ⇒
/// — and the shapes are all different ⇒ ⇒ ⇒ (a severity, a bucket, a chain
/// of two spans, a parent) ⇒ ⇒ ⇒ ⇒.
fn telemetry() -> Telemetry {
    let mut service_known = BTreeMap::new();
    service_known.insert("service.name".to_string(), "checkout".to_string());
    let mut host_known = BTreeMap::new();
    host_known.insert("host.name".to_string(), "node-1".to_string());

    let resources = vec![
        OtelResource {
            resource_id: "res-service".to_string(),
            kind: "service".to_string(),
            known: service_known,
            ..Default::default()
        },
        OtelResource {
            resource_id: "res-host".to_string(),
            kind: "host".to_string(),
            known: host_known,
            ..Default::default()
        },
    ];

    let logs = vec![
        OtelLog {
            resource_id: "res-service".to_string(),
            scope_name: Some("checkout".to_string()),
            timestamp: at(1_700_000_010),
            observed_timestamp: Some(at(1_700_000_010)),
            severity_number: Some(9),
            severity_text: Some("INFO".to_string()),
            body: Some("the order went through".to_string()),
            trace_id: Some("5b8efff798038103d269b633813fc60c".to_string()),
            attributes: attributes("/checkout", 200),
            ..Default::default()
        },
        OtelLog {
            resource_id: "res-host".to_string(),
            scope_name: Some("checkout".to_string()),
            timestamp: at(1_700_000_020),
            observed_timestamp: Some(at(1_700_000_021)),
            severity_number: Some(13),
            severity_text: Some("WARN".to_string()),
            body: Some("the cart is slow".to_string()),
            trace_id: Some("5b8efff798038103d269b633813fc60c".to_string()),
            attributes: attributes("/cart", 200),
            ..Default::default()
        },
        OtelLog {
            resource_id: "res-service".to_string(),
            scope_name: Some("checkout".to_string()),
            timestamp: at(1_700_000_030),
            observed_timestamp: Some(at(1_700_000_030)),
            severity_number: Some(17),
            severity_text: Some("ERROR".to_string()),
            body: Some("the payment failed".to_string()),
            trace_id: Some("6b8efff798038103d269b633813fc60c".to_string()),
            attributes: attributes("/pay", 500),
            ..Default::default()
        },
    ];

    let metrics = vec![
        OtelMetric {
            resource_id: "res-service".to_string(),
            scope_name: Some("checkout".to_string()),
            name: "http.server.duration".to_string(),
            kind: "gauge".to_string(),
            timestamp: at(1_700_000_040),
            value: Some(12.5),
            unit: Some("ms".to_string()),
            attributes: attributes("/checkout", 200),
            ..Default::default()
        },
        OtelMetric {
            resource_id: "res-host".to_string(),
            scope_name: Some("checkout".to_string()),
            name: "queue.depth".to_string(),
            kind: "sum".to_string(),
            timestamp: at(1_700_000_050),
            value: Some(3.0),
            unit: Some("1".to_string()),
            attributes: attributes("/cart", 200),
            ..Default::default()
        },
    ];

    let spans = vec![
        OtelSpan {
            resource_id: "res-service".to_string(),
            scope_name: Some("checkout".to_string()),
            trace_id: "5b8efff798038103d269b633813fc60c".to_string(),
            span_id: "eee19b7ec3c1b174".to_string(),
            parent_span_id: None,
            name: "POST /checkout".to_string(),
            kind: "server".to_string(),
            start_timestamp: at(1_700_000_000),
            end_timestamp: Some(at(1_700_000_050)),
            status_code: Some(1),
            attributes: attributes("/checkout", 200),
            ..Default::default()
        },
        OtelSpan {
            resource_id: "res-service".to_string(),
            scope_name: Some("checkout".to_string()),
            trace_id: "5b8efff798038103d269b633813fc60c".to_string(),
            span_id: "fff19b7ec3c1b174".to_string(),
            parent_span_id: Some("eee19b7ec3c1b174".to_string()),
            name: "SELECT cart".to_string(),
            kind: "internal".to_string(),
            start_timestamp: at(1_700_000_010),
            end_timestamp: Some(at(1_700_000_030)),
            status_code: Some(1),
            attributes: attributes("/cart", 200),
            ..Default::default()
        },
    ];

    let profiles = vec![OtelProfile {
        resource_id: "res-service".to_string(),
        scope_name: Some("checkout".to_string()),
        profile_id: "aabbccddeeff00112233445566778899".to_string(),
        start_timestamp: at(1_700_000_000),
        duration_nanos: Some(50_000_000),
        ..Default::default()
    }];

    (resources, logs, metrics, spans, profiles)
}

/// The engines — the four of them, with the same telemetry in each.
struct Engines {
    _dir: Temp,
    duck: Db,
    sqlite: SqliteBackend,
    postgres: Option<PostgresBackend>,
    clickhouse: Option<ClickHouseBackend>,
}

impl Engines {
    fn new(name: &str) -> Self {
        let dir = Temp::new(name);
        let duck = Db::open(&dir.0.join("data.duckdb"), "128MB").unwrap();
        let sqlite = SqliteBackend::open(&dir.0.join("data.sqlite")).unwrap();

        let mut postgres = None;
        match std::env::var("SUMIMI_TEST_PG") {
            Ok(url) => {
                let url = sibling_database(&url, &format!("sumimi_otel_{name}"));
                ensure_database(&url, &format!("sumimi_otel_{name}"));
                let backend = PostgresBackend::connect(&url).unwrap();
                backend.reset().unwrap();
                postgres = Some(backend);
            }
            Err(_) => eprintln!("skipped: SUMIMI_TEST_PG is not set"),
        }

        let mut clickhouse = None;
        match std::env::var("SUMIMI_TEST_CLICKHOUSE") {
            Ok(url) => {
                let chdir = dir.0.join("clickhouse");
                std::fs::create_dir_all(&chdir).unwrap();
                let user = std::env::var("SUMIMI_TEST_CLICKHOUSE_USER")
                    .ok()
                    .filter(|value| !value.is_empty());
                let password = std::env::var("SUMIMI_TEST_CLICKHOUSE_PASSWORD")
                    .ok()
                    .filter(|value| !value.is_empty());
                let backend = ClickHouseBackend::connect(
                    &url,
                    &format!("sumimi_otel_{name}"),
                    &chdir,
                    user.as_deref(),
                    password.as_deref(),
                )
                .unwrap();
                backend.reset().unwrap();
                clickhouse = Some(backend);
            }
            Err(_) => eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set"),
        }

        let engines = Engines {
            _dir: dir,
            duck,
            sqlite,
            postgres,
            clickhouse,
        };
        engines.give_the_telemetry();
        engines
    }

    /// The telemetry — written through the product's own path.
    fn give_the_telemetry(&self) {
        let (resources, logs, metrics, spans, profiles) = telemetry();
        let mut engines: Vec<&dyn Storage> = vec![&self.duck, &self.sqlite];
        if let Some(backend) = self.postgres.as_ref() {
            engines.push(backend);
        }
        if let Some(backend) = self.clickhouse.as_ref() {
            engines.push(backend);
        }
        for engine in engines {
            engine
                .write_otel(ORG, &resources, &logs, &metrics, &spans, &profiles)
                .unwrap();
        }
    }

    /// The engines that are there — DuckDB, SQLite, and the two servers if
    /// they were given.
    fn all(&self) -> Vec<(&'static str, &dyn Storage)> {
        let mut out: Vec<(&'static str, &dyn Storage)> =
            vec![("DuckDB", &self.duck), ("SQLite", &self.sqlite)];
        if let Some(backend) = self.postgres.as_ref() {
            out.push(("PostgreSQL", backend));
        }
        if let Some(backend) = self.clickhouse.as_ref() {
            out.push(("ClickHouse", backend));
        }
        out
    }
}

/// The URL of the database next to this one.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// Make sure the database exists — a missing one is not an error.
fn ensure_database(url: &str, name: &str) {
    let admin = sibling_database(url, "postgres");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let Ok((client, connection)) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await
        else {
            eprintln!("skipped: the server at {admin} does not answer");
            return;
        };
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let _ = client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await;
    });
}

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// **The questions** — the readers, and what they are asked.
fn questions() -> Vec<(String, OtelQuery)> {
    let (start, end) = window();
    let mut out: Vec<(String, OtelQuery)> = Vec::new();

    let plain = OtelQuery::new(ORG, start, end, 60_000_000_000);
    out.push(("the plain window".to_string(), plain.clone()));

    let mut with_severity = plain.clone();
    with_severity.severities = vec![17];
    out.push(("the errors only".to_string(), with_severity));

    let mut with_text = plain.clone();
    with_text.text = Some("payment".to_string());
    out.push(("the text".to_string(), with_text));

    let mut one_resource = plain.clone();
    one_resource.resource_ids = vec!["res-host".to_string()];
    out.push(("one resource".to_string(), one_resource));

    let mut one_trace = plain.clone();
    one_trace.trace_id = Some("5b8efff798038103d269b633813fc60c".to_string());
    out.push(("one trace".to_string(), one_trace));

    let mut one_metric = plain.clone();
    one_metric.metric_name = Some("http.server.duration".to_string());
    one_metric.group_by = Some("http.route".to_string());
    out.push(("one metric, grouped".to_string(), one_metric));

    let mut facet = plain.clone();
    facet.facet_signal = Some(Signal::Logs);
    facet.facet_attribute = Some("http.route".to_string());
    out.push(("the facet".to_string(), facet));

    out
}

/// **The answers of one engine** — the same list on every engine.
fn answers(engine: &dyn Storage, query: &OtelQuery, who: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();

    out.push((
        "the overview".to_string(),
        json(&engine.otel_overview(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the log page".to_string(),
        json(&engine.otel_log_page(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the span page".to_string(),
        json(&engine.otel_span_page(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the traces".to_string(),
        json(&engine.otel_traces(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the profiles".to_string(),
        json(&engine.otel_profiles(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the extent".to_string(),
        json(&engine.otel_extent(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the series".to_string(),
        json(&engine
            .otel_series(query)
            .unwrap_or_else(|e| panic!("{who}: {e}"))
            .iter()
            .map(|row| {
                json(&(
                    row.at_nanos,
                    &row.resource_id,
                    &row.value,
                    &row.kind,
                    &row.unit,
                    row.count,
                    row.sum,
                    row.min,
                    row.max,
                ))
            })
            .collect::<Vec<_>>()),
    ));
    out.push((
        "the metric names".to_string(),
        json(&engine.otel_metric_names(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the facet".to_string(),
        json(&engine.otel_facet(query).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the logs".to_string(),
        json(&engine.otel_logs(ORG, 100).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the metrics".to_string(),
        json(&engine.otel_metrics(ORG, None, 100).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));
    out.push((
        "the resources".to_string(),
        json(&engine.otel_resources(ORG).unwrap_or_else(|e| panic!("{who}: {e}"))),
    ));

    out
}

/// **The differences between two sets of answers** — the empty list when they
/// are the same.
fn differences(what: &str, expected: &[(String, String)], got: &[(String, String)]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if expected.len() != got.len() {
        found.push(format!(
            "there are {} answers on DuckDB and {} on {what}",
            expected.len(),
            got.len()
        ));
    }
    for ((name, left), (_, right)) in expected.iter().zip(got.iter()) {
        if left != right {
            found.push(format!(
                "{name}\n    on DuckDB: {left}\n    on {what}: {right}"
            ));
        }
    }
    found
}

/// **The telemetry must read back the same on the four engines.**
#[test]
fn the_four_engines_answer_the_same_about_the_telemetry() {
    let engines = Engines::new("questions");
    let mut found: Vec<String> = Vec::new();
    for (what, query) in questions() {
        let expected = answers(&engines.duck, &query, "DuckDB");
        for (name, engine) in engines.all() {
            if name == "DuckDB" {
                continue;
            }
            found.extend(differences(
                &format!("{name}, {what}"),
                &expected,
                &answers(engine, &query, name),
            ));
        }
    }
    assert!(
        found.is_empty(),
        "{} answer(s) differ:\n{}",
        found.len(),
        found.join("\n")
    );
}
