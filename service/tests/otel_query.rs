//! The telemetry's reads — **the numbers the dashboard shows**.
//!
//! The queries are written once (see [`sumimi_service::query`]) and every
//! engine runs them ⇒ ⇒ — so the tests here are about the **口径**: what a
//! payload has to become on the screen ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The exact numbers are asserted** ⇒ ⇒ — not "more than zero" ⇒ ⇒
//! ⇒ — because a count that is a little wrong is a count that is wrong ⇒ ⇒
//! ⇒.
//!
//! ⇒ ⇒ **DuckDB is always tested** ⇒ ⇒ — and PostgreSQL and ClickHouse are
//! tested when the servers are there (`SUMIMI_TEST_PG` ·
//! `SUMIMI_TEST_CLICKHOUSE`) ⇒ ⇒ ⇒ — so a statement that runs on one engine
//! and not on another is caught here ⇒ ⇒ ⇒.

use sumimi_service::otel::{
    self, ExportLogsRequest, ExportMetricsRequest, ExportProfilesRequest, ExportTracesRequest,
    OtelQuery,
};
use sumimi_service::pool::Db;
use sumimi_service::sqlite::SqliteBackend;
use sumimi_service::storage::Storage;

/// **The moment the data is at** — nanoseconds.
///
/// ⇒ ⇒ **It is a whole minute** ⇒ ⇒ — so the minute buckets of the tests
/// are the absolute multiples of the width ⇒ ⇒ ⇒.
const T0: i64 = 1_794_000_000_000_000_000;

/// **A minute** — the bucket the tests use.
const MINUTE: i64 = 60_000_000_000;

// --------------------------------------------------------------------------------------
// The data
// --------------------------------------------------------------------------------------

/// **One log record** — the moment, the severity and the body.
type Record = (i64, i32, &'static str, &'static str);

/// **The log payload** — the resources, and the records of each.
///
/// ⇒ ⇒ **The resource's attributes are its identity** ⇒ ⇒ — so two groups
/// with different names are two resources ⇒ ⇒ ⇒.
fn logs_request(groups: &[(&'static str, Vec<Record>)]) -> ExportLogsRequest {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(service, records)| {
            let records: Vec<serde_json::Value> = records
                .iter()
                .map(|(at, severity, text, body)| {
                    serde_json::json!({
                        "timeUnixNano": at.to_string(),
                        "severityNumber": severity,
                        "severityText": text,
                        "body": {"stringValue": body},
                        "eventName": "checkout.finished",
                        "droppedAttributesCount": 2,
                        "traceId": "00000000000000000000000000000001",
                    })
                })
                .collect();
            serde_json::json!({
                "resource": {
                    "attributes": [
                        {"key": "service.name", "value": {"stringValue": service}},
                        {"key": "host.name", "value": {"stringValue": "node-3"}},
                    ],
                    "droppedAttributesCount": 3
                },
                "scopeLogs": [{"scope": {"name": "sumimi"}, "logRecords": records}],
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({ "resourceLogs": groups })).unwrap()
}

/// **The metric payload** — the resources, and the points of each.
///
/// One point is the moment, the value and the route.
type Point = (i64, f64, &'static str);

fn metrics_request(groups: &[(&'static str, Vec<Point>)]) -> ExportMetricsRequest {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(service, points)| {
            let points: Vec<serde_json::Value> = points
                .iter()
                .map(|(at, value, route)| {
                    serde_json::json!({
                        "timeUnixNano": at.to_string(),
                        "asDouble": value,
                        "attributes": [
                            {"key": "http.route", "value": {"stringValue": route}}
                        ],
                    })
                })
                .collect();
            serde_json::json!({
                "resource": {
                    "attributes": [
                        {"key": "service.name", "value": {"stringValue": service}},
                        {"key": "host.name", "value": {"stringValue": "node-3"}},
                    ],
                    "droppedAttributesCount": 3
                },
                "scopeMetrics": [{
                    "scope": {"name": "sumimi"},
                    "metrics": [{
                        "name": "http.server.duration",
                        "unit": "ms",
                        "gauge": {"dataPoints": points},
                    }],
                }],
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({ "resourceMetrics": groups })).unwrap()
}

/// **The histogram payload** — one point that carries a distribution.
fn histogram_request(service: &'static str, at: i64, count: u64, sum: f64, min: f64, max: f64) -> ExportMetricsRequest {
    serde_json::from_value(serde_json::json!({
        "resourceMetrics": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": service}},
                    {"key": "host.name", "value": {"stringValue": "node-3"}},
                ],
                "droppedAttributesCount": 3
            },
            "scopeMetrics": [{
                "scope": {"name": "sumimi"},
                "metrics": [{
                    "name": "http.server.size",
                    "unit": "By",
                    "histogram": {"dataPoints": [{
                        "timeUnixNano": at.to_string(),
                        "count": count.to_string(),
                        "sum": sum,
                        "min": min,
                        "max": max,
                    }]},
                }],
            }],
        }]
    }))
    .unwrap()
}

/// **The payload of the facts a metric carries besides its numbers** ⇒ ⇒ — the
/// description, the temporality, the window, the scale, the quantiles ⇒ ⇒
/// ⇒.
fn facts_request(service: &'static str, at: i64) -> ExportMetricsRequest {
    serde_json::from_value(serde_json::json!({
        "resourceMetrics": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": service}},
                    {"key": "host.name", "value": {"stringValue": "node-3"}},
                ],
                "droppedAttributesCount": 3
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
                                "startTimeUnixNano": (at - 60_000_000_000).to_string(),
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
                    {
                        "name": "rpc.server.duration",
                        "unit": "ms",
                        "exponentialHistogram": {
                            "aggregationTemporality": 1,
                            "dataPoints": [{
                                "timeUnixNano": at.to_string(),
                                "count": "3",
                                "sum": 9.0,
                                "scale": 3,
                                "zeroCount": "1",
                                "positive": {"offset": -2, "bucketCounts": ["1", "1"]},
                                "negative": {"offset": 0, "bucketCounts": []},
                            }],
                        },
                    },
                    {
                        "name": "http.server.request.duration",
                        "unit": "ms",
                        "summary": {"dataPoints": [{
                            "timeUnixNano": at.to_string(),
                            "count": "4",
                            "sum": 12.5,
                            "quantileValues": [
                                {"quantile": 0.5, "value": 2.0},
                                {"quantile": 0.99, "value": 4.0},
                            ],
                        }]},
                    },
                ],
            }],
        }]
    }))
    .unwrap()
}

/// **The traces payload** — the resources, and the spans of each.
///
/// ⇒ ⇒ **The ids are hex on the wire** ⇒ ⇒ — the JSON encoding of a span's
/// `traceId` and `spanId` is hex ⇒ ⇒ ⇒ — and that is how they are written
/// here ⇒ ⇒ ⇒.
fn traces_request(groups: &[(&'static str, Vec<Span>)]) -> ExportTracesRequest {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(service, spans)| {
            let spans: Vec<serde_json::Value> = spans
                .iter()
                .map(|span| {
                    serde_json::json!({
                        "traceId": span.trace,
                        "spanId": span.span,
                        "parentSpanId": span.parent,
                        "name": span.name,
                        "kind": span.kind,
                        "startTimeUnixNano": span.start.to_string(),
                        "endTimeUnixNano": span.end.to_string(),
                        "status": {"code": span.status},
                        "attributes": [
                            {"key": "http.route", "value": {"stringValue": span.route}}
                        ],
                    })
                })
                .collect();
            serde_json::json!({
                "resource": {
                    "attributes": [
                        {"key": "service.name", "value": {"stringValue": service}},
                        {"key": "host.name", "value": {"stringValue": "node-3"}},
                    ]
                },
                "scopeSpans": [{"scope": {"name": "sumimi"}, "spans": spans}],
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({ "resourceSpans": groups })).unwrap()
}

/// **The profiles payload** — the resources, and the profiles of each.
///
/// ⇒ ⇒ **A profile is a dictionary with samples in it** ⇒ ⇒ — the samples
/// point at the profile's own tables by index ⇒ ⇒ ⇒ — and the tables come
/// with it ⇒ ⇒ ⇒.
fn profiles_request(groups: &[(&'static str, Vec<(i64, i64)>)]) -> ExportProfilesRequest {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(service, profiles)| {
            let profiles: Vec<serde_json::Value> = profiles
                .iter()
                .map(|(at, duration)| {
                    serde_json::json!({
                        "profileId": "AAAAAAAAAAAAAAAAAAAAAA==",
                        "timeNanos": at.to_string(),
                        "durationNanos": duration.to_string(),
                        "periodType": {"typeStrindex": 1, "unitStrindex": 2},
                        "period": "10000000",
                        "commentStrindices": [3],
                        "stringTable": ["", "cpu", "nanoseconds", "the hot path"],
                        "sampleType": [{"typeStrindex": 1, "unitStrindex": 2}],
                        "sample": [{
                            "locationsStartIndex": 0,
                            "locationsLength": 1,
                            "value": ["1200"],
                            "attributeIndices": [0],
                        }],
                        "attributeTable": [
                            {"key": "thread.name", "value": {"stringValue": "worker-3"}}
                        ],
                        "locationTable": [{
                            "mappingIndex": 0,
                            "address": "4198400",
                            "line": [{"functionIndex": 0, "line": "42"}],
                        }],
                        "locationIndices": [0],
                        "functionTable": [{"nameStrindex": 5, "startLine": "30"}],
                        "mappingTable": [{"memoryStart": "4194304", "filenameStrindex": 4}],
                        "attributes": [
                            {"key": "profile.name", "value": {"stringValue": service}}
                        ],
                        "droppedAttributesCount": 2,
                        "originalPayloadFormat": "pprof",
                        "originalPayload": "CAE=",
                    })
                })
                .collect();
            serde_json::json!({
                "resource": {
                    "attributes": [
                        {"key": "service.name", "value": {"stringValue": service}},
                        {"key": "host.name", "value": {"stringValue": "node-3"}},
                    ],
                    "droppedAttributesCount": 3
                },
                "scopeProfiles": [{"scope": {"name": "sumimi"}, "profiles": profiles}],
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({ "resourceProfiles": groups })).unwrap()
}

/// **One span** — the ids, the name, the kind, the two moments and the
/// status.
struct Span {
    trace: &'static str,
    span: &'static str,
    parent: &'static str,
    name: &'static str,
    kind: i32,
    start: i64,
    end: i64,
    status: i32,
    route: &'static str,
}

/// **The trace the tests write** — three spans, one under the other.
const TRACE: &str = "0af7651916cd43dd8448eb211c80319c";

/// **The second trace** — one span, so the filter has something to keep out.
const OTHER_TRACE: &str = "b7ad6b7169203331";

/// **The spans of one request** — the edge, the checkout and the bank.
///
/// ⇒ ⇒ **The chain is a tree** ⇒ ⇒ — the edge's span is the root, the
/// checkout's is its child and the bank's is the child's child ⇒ ⇒ ⇒.
fn spans() -> Vec<(&'static str, Vec<Span>)> {
    vec![
        (
            "edge-gateway",
            vec![Span {
                trace: TRACE,
                span: "0000000000000001",
                parent: "",
                name: "POST /checkout",
                kind: 2,
                start: T0,
                end: T0 + 50_000_000,
                status: 2,
                route: "/checkout",
            }],
        ),
        (
            "checkout-api",
            vec![Span {
                trace: TRACE,
                span: "0000000000000002",
                parent: "0000000000000001",
                name: "checkout-api.charge",
                kind: 3,
                start: T0 + 5_000_000,
                end: T0 + 45_000_000,
                status: 2,
                route: "/checkout",
            }],
        ),
        (
            "payment-gateway",
            vec![
                Span {
                    trace: TRACE,
                    span: "0000000000000003",
                    parent: "0000000000000002",
                    name: "payment-gateway.charge",
                    kind: 2,
                    start: T0 + 10_000_000,
                    end: T0 + 40_000_000,
                    status: 1,
                    route: "/pay",
                },
                // **A span of another trace** ⇒ ⇒ — so the filter has
                // something to keep out ⇒ ⇒ ⇒.
                Span {
                    trace: OTHER_TRACE,
                    span: "0000000000000004",
                    parent: "",
                    name: "POST /cart",
                    kind: 2,
                    start: T0 + 60_000_000,
                    end: T0 + 70_000_000,
                    status: 1,
                    route: "/cart",
                },
            ],
        ),
    ]
}

/// **The records the tests write** — two resources, eight records.
///
/// | the moment | the resource | the severity | the body |
/// | --- | --- | ---: | --- |
/// | T0 | checkout | 9 | the order went through |
/// | T0 + 5s | basket | 9 | the basket was opened |
/// | T0 + 10s | checkout | 17 | the payment failed |
/// | T0 + 20s | checkout | 21 | the cart is on fire |
/// | T0 + 30s | basket | 17 | the payment failed |
/// | T0 + 70s | checkout | 5 | a debug line |
/// | T0 + 90s | basket | 9 | the basket was closed |
/// | T0 + 130s | checkout | 13 | a warning line |
///
/// ⇒ ⇒ **Three of them are errors** ⇒ ⇒ — two in `checkout` (17 and 21) and
/// one in `basket` ⇒ ⇒ ⇒.
fn records() -> Vec<(&'static str, Vec<Record>)> {
    vec![
        (
            "checkout",
            vec![
                (T0, 9, "INFO", "the order went through"),
                (T0 + 10_000_000_000, 17, "ERROR", "the payment failed"),
                (T0 + 20_000_000_000, 21, "FATAL", "the cart is on fire"),
                (T0 + 70_000_000_000, 5, "DEBUG", "a debug line"),
                (T0 + 130_000_000_000, 13, "WARN", "a warning line"),
            ],
        ),
        (
            "basket",
            vec![
                (T0 + 5_000_000_000, 9, "INFO", "the basket was opened"),
                (T0 + 30_000_000_000, 17, "ERROR", "the payment failed"),
                (T0 + 90_000_000_000, 9, "INFO", "the basket was closed"),
            ],
        ),
    ]
}

/// **The points the tests write** — the gauge of two resources.
fn points() -> Vec<(&'static str, Vec<Point>)> {
    vec![
        (
            "checkout",
            vec![
                (T0, 10.0, "/cart"),
                (T0 + 10_000_000_000, 20.0, "/checkout"),
                (T0 + 70_000_000_000, 30.0, "/cart"),
            ],
        ),
        ("basket", vec![(T0 + 5_000_000_000, 7.0, "/cart")]),
    ]
}

/// **The window the tests ask for** — the first two minutes.
fn window(start: i64, end: i64) -> OtelQuery {
    OtelQuery::new(org(), start, end, MINUTE)
}

/// **The org the tests write into** — and it is the one the queries ask for.
///
/// ⇒ ⇒ **It is the org of this run** ⇒ ⇒ — the servers are shared, and the
/// rows of the last run must not be counted again ⇒ ⇒ ⇒.
fn org() -> &'static str {
    static ORG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ORG.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or(0);
        format!("otel-{}-{}", std::process::id(), nanos)
    })
}

// --------------------------------------------------------------------------------------
// The checks — the same ones on every engine
// --------------------------------------------------------------------------------------

/// **A payload becomes the counts it should.**
///
/// ⇒ ⇒ **The exact numbers** ⇒ ⇒ — eight records, three of them errors, two
/// resources ⇒ ⇒ ⇒.
fn the_counts_are_the_counts(storage: &dyn Storage) {
    let query = window(T0, T0 + 2 * MINUTE);
    let overview = storage.otel_overview(&query).unwrap();

    // **The totals** — the records, the errors and the resources.
    let (logs, errors, resources) = overview.totals();
    assert_eq!(logs, 7, "seven records are inside the window");
    assert_eq!(errors, 3, "three of them are errors");
    assert_eq!(resources, 2, "two resources report");

    // **Per resource** — the counts of each.
    let by_resource: Vec<(String, i64, i64)> = overview
        .resources
        .iter()
        .map(|row| (row.resource_id.clone(), row.logs, row.errors))
        .collect();
    assert_eq!(by_resource.len(), 2, "two resources");

    // **The buckets** — a minute each, and the boundaries are absolute
    // multiples of the width.
    let checkout_id = by_resource
        .iter()
        .find(|(_, logs, _)| *logs == 4)
        .map(|(id, _, _)| id.clone())
        .expect("the resource with four records");
    let basket_id = by_resource
        .iter()
        .find(|(_, logs, _)| *logs == 3)
        .map(|(id, _, _)| id.clone())
        .expect("the resource with three records");

    let buckets_of = |id: &str| -> Vec<(i64, i64, i64)> {
        overview
            .buckets_of(id)
            .iter()
            .map(|bucket| (bucket.at_nanos, bucket.logs, bucket.errors))
            .collect()
    };
    assert_eq!(
        buckets_of(&checkout_id),
        vec![(T0, 3, 2), (T0 + MINUTE, 1, 0)],
        "checkout's two buckets"
    );
    assert_eq!(
        buckets_of(&basket_id),
        vec![(T0, 2, 1), (T0 + MINUTE, 1, 0)],
        "basket's two buckets"
    );
    for (at, _, _) in overview
        .buckets
        .iter()
        .map(|row| (row.bucket.at_nanos, row.bucket.logs, row.bucket.errors))
    {
        assert_eq!(
            at % MINUTE,
            0,
            "the bucket is an absolute multiple of the width"
        );
    }

    // **Per severity** — the counts of each.
    let mut severities: Vec<(Option<i32>, i64)> = overview
        .severities
        .iter()
        .map(|row| (row.severity_number, row.logs))
        .collect();
    severities.sort();
    assert_eq!(
        severities,
        vec![(Some(5), 1), (Some(9), 3), (Some(17), 2), (Some(21), 1)],
        "the severities of the window"
    );
}

/// **The window keeps the records that are outside it out.**
fn the_window_keeps_the_rest_out(storage: &dyn Storage) {
    // **The first minute** — three of the records are after it.
    let query = window(T0, T0 + MINUTE);
    let overview = storage.otel_overview(&query).unwrap();
    let (logs, errors, _) = overview.totals();
    assert_eq!(logs, 5, "five records are inside the first minute");
    assert_eq!(errors, 3, "and all three errors are inside it");

    // **The whole of the data** — eight records, three errors.
    let query = window(T0 - MINUTE, T0 + 10 * MINUTE);
    let overview = storage.otel_overview(&query).unwrap();
    let (logs, errors, _) = overview.totals();
    assert_eq!(logs, 8, "eight records are inside the wide window");
    assert_eq!(errors, 3, "and the errors are the same three");
}

/// **The severity filter keeps the rest out.**
fn the_severity_filter_keeps_the_rest_out(storage: &dyn Storage) {
    let mut query = window(T0, T0 + 10 * MINUTE);
    query.severities = vec![17, 21];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 3, "only the errors are left");
    for log in &logs {
        assert!(
            matches!(log.severity_number, Some(17) | Some(21)),
            "the record is an error"
        );
    }

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.severities = vec![9, 13];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 4, "the three info lines and the warning are left");
    for log in &logs {
        assert!(
            matches!(log.severity_number, Some(9) | Some(13)),
            "the record is one of the two severities"
        );
    }

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.severities = vec![5];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 1, "only the debug line is left");

    // **And the severities in between stay out** ⇒ ⇒ — the list is not a
    // range ⇒ ⇒ — so "the info lines and the errors" leaves the warning
    // behind ⇒ ⇒ ⇒ ⇒.
    let mut query = window(T0, T0 + 10 * MINUTE);
    query.severities = vec![9, 17, 21];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(
        logs.len(),
        6,
        "the three info lines and the three errors, and not the warning"
    );
    for log in &logs {
        assert!(
            !matches!(log.severity_number, Some(13)),
            "the warning is not in the list"
        );
    }
}

/// **The text filter keeps the rest out.**
fn the_text_filter_keeps_the_rest_out(storage: &dyn Storage) {
    let mut query = window(T0, T0 + 10 * MINUTE);
    query.text = Some("PAYMENT".to_string());
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 2, "the two records that talk about the payment");
    for log in &logs {
        assert!(
            log.body.as_deref().unwrap_or("").contains("payment"),
            "the body has the text in it"
        );
    }

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.text = Some("nothing here".to_string());
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 0, "no record has that text in it");
}

/// **The resource filter takes a list** — a service is a set of pods, and
/// the pods are the resources.
fn the_resource_filter_takes_a_list(storage: &dyn Storage) {
    // **The resources are two** ⇒ ⇒ — and their ids are the hash of their
    // attributes ⇒ ⇒ ⇒ — so the overview says which they are ⇒ ⇒ ⇒.
    let query = window(T0, T0 + 10 * MINUTE);
    let overview = storage.otel_overview(&query).unwrap();
    assert_eq!(overview.resources.len(), 2, "two resources");
    let ids: Vec<String> = overview
        .resources
        .iter()
        .map(|row| row.resource_id.clone())
        .collect();
    let counts: Vec<i64> = overview.resources.iter().map(|row| row.logs).collect();

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.resource_ids = vec![ids[0].clone()];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), counts[0] as usize, "the records of that resource");
    for log in &logs {
        assert_eq!(log.resource_id, ids[0], "the record is that resource's");
    }

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.resource_ids = ids.clone();
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(
        logs.len(),
        (counts[0] + counts[1]) as usize,
        "both resources are in the answer"
    );
    for log in &logs {
        assert!(
            log.resource_id == ids[0] || log.resource_id == ids[1],
            "the record is one of the two"
        );
    }

    let mut query = window(T0, T0 + 10 * MINUTE);
    query.resource_ids = vec!["nobody".to_string()];
    let logs = storage.otel_log_page(&query).unwrap();
    assert_eq!(logs.len(), 0, "no resource is that one");
}

/// **The cursor pages through the records** — none is repeated, none is
/// skipped.
fn the_cursor_pages(storage: &dyn Storage) {
    let mut query = window(T0, T0 + 10 * MINUTE);
    query.limit = 3;
    let first = storage.otel_log_page(&query).unwrap();
    assert_eq!(first.len(), 3, "the first page has three records");
    // **The newest first.**
    assert!(first[0].timestamp > first[1].timestamp);
    assert!(first[1].timestamp > first[2].timestamp);

    let mut seen: Vec<i64> = first.iter().map(|log| log.timestamp).collect();
    let mut cursor = first.last().unwrap().timestamp;

    let mut pages = 1;
    while seen.len() < 8 {
        let mut query = window(T0, T0 + 10 * MINUTE);
        query.limit = 3;
        query.before_nanos = Some(cursor);
        let page = storage.otel_log_page(&query).unwrap();
        if page.is_empty() {
            break;
        }
        pages += 1;
        for log in &page {
            assert!(
                !seen.contains(&log.timestamp),
                "the record at {} is not on two pages",
                log.timestamp
            );
            assert!(log.timestamp < cursor, "the page is older than the cursor");
            seen.push(log.timestamp);
        }
        cursor = page.last().unwrap().timestamp;
        if pages > 5 {
            break;
        }
    }
    assert_eq!(pages, 3, "eight records make three pages of three");
    assert_eq!(seen.len(), 8, "every record was on exactly one page");
}

/// **The series of a metric** — the buckets, and what is in them.
fn the_series_is_the_series(storage: &dyn Storage) {
    let mut query = window(T0, T0 + 2 * MINUTE);
    query.metric_name = Some("http.server.duration".to_string());
    let rows = storage.otel_series(&query).unwrap();

    // **The buckets are absolute multiples of the width.**
    for row in &rows {
        assert_eq!(
            row.at_nanos % MINUTE,
            0,
            "the bucket is an absolute multiple of the width"
        );
    }

    // **Without a group-by** — one series per resource.
    let series = otel::fold_series(None, rows);
    assert_eq!(series.len(), 2, "two resources report the metric");
    let checkout = series
        .iter()
        .find(|one| one.buckets.len() == 2)
        .expect("the resource with two buckets");
    assert_eq!(checkout.buckets.len(), 2, "checkout has two buckets");
    assert_eq!(checkout.buckets[0].at_nanos, T0, "the first bucket is at T0");
    assert_eq!(checkout.buckets[1].at_nanos, T0 + MINUTE, "the second is a minute later");
    // **The first bucket holds two points — 10 and 20.**
    assert_eq!(checkout.buckets[0].count, 2, "two points are in the bucket");
    assert_eq!(checkout.buckets[0].sum, 30.0, "their total is 30");
    assert_eq!(checkout.buckets[0].min, 10.0, "the smallest is 10");
    assert_eq!(checkout.buckets[0].max, 20.0, "the largest is 20");
    // **The second holds one — 30.**
    assert_eq!(checkout.buckets[1].count, 1);
    assert_eq!(checkout.buckets[1].sum, 30.0);
    assert_eq!(checkout.buckets[1].min, 30.0);
    assert_eq!(checkout.buckets[1].max, 30.0);

    // **With a group-by** — one series per resource and per route.
    let mut query = window(T0, T0 + 2 * MINUTE);
    query.metric_name = Some("http.server.duration".to_string());
    query.group_by = Some("http.route".to_string());
    let rows = storage.otel_series(&query).unwrap();
    let series = otel::fold_series(Some("http.route"), rows);
    assert_eq!(series.len(), 3, "three series: two routes and two resources");
    let cart = series
        .iter()
        .find(|one| one.key == "http.route=/cart" && one.buckets.len() == 2)
        .expect("the /cart series of the resource with two buckets");
    assert_eq!(cart.buckets[0].count, 1, "one point of /cart in the first bucket");
    assert_eq!(cart.buckets[0].sum, 10.0);
    assert_eq!(cart.buckets[1].sum, 30.0, "and one in the second");
}

/// **The histogram's point is a distribution** — the bucket says so.
fn the_histogram_says_what_it_holds(storage: &dyn Storage) {
    let mut query = window(T0, T0 + 2 * MINUTE);
    query.metric_name = Some("http.server.size".to_string());
    let rows = storage.otel_series(&query).unwrap();
    assert_eq!(rows.len(), 1, "one bucket holds the point");
    let row = &rows[0];
    assert_eq!(row.count, 4, "the bucket holds the four observations");
    assert_eq!(row.sum, 10.0, "their total is ten");
    assert_eq!(row.min, 1.0, "the smallest is one");
    assert_eq!(row.max, 4.0, "the largest is four");
}

/// **The names of the metrics** — and how many points each has.
fn the_metric_names(storage: &dyn Storage) {
    let query = window(T0, T0 + 10 * MINUTE);
    let names = storage.otel_metric_names(&query).unwrap();
    let names: Vec<(String, i64, i64)> = names
        .iter()
        .map(|row| (row.name.clone(), row.points, row.resources))
        .collect();
    assert_eq!(
        names,
        vec![
            ("http.server.duration".to_string(), 4, 2),
            ("checkout.server.duration".to_string(), 1, 1),
            ("http.server.request.duration".to_string(), 1, 1),
            ("http.server.size".to_string(), 1, 1),
            ("rpc.server.duration".to_string(), 1, 1),
        ],
        "the five metrics of the window"
    );
}

/// **The metric keeps the facts besides its numbers** ⇒ ⇒ — the
/// description, the temporality, the window, the scale, the zeroes and the
/// quantiles ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **These are the fields the standard defines** ⇒ ⇒ — and a metric
/// without them is a number with no meaning ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn the_metric_keeps_its_facts(storage: &dyn Storage) {
    let metrics = storage
        .otel_metrics(org(), Some("checkout.server.duration"), 10)
        .unwrap();
    assert_eq!(metrics.len(), 1, "one point");
    let metric = &metrics[0];
    assert_eq!(
        metric.description.as_deref(),
        Some("The time the server took."),
        "the description"
    );
    assert_eq!(
        metric.aggregation_temporality.as_deref(),
        Some("cumulative"),
        "the temporality"
    );
    assert_eq!(
        metric.start_timestamp,
        Some(T0 + 5_000_000_000 - 60_000_000_000),
        "the window"
    );
    assert_eq!(metric.count, Some(4), "the count");
    assert_eq!(metric.min, Some(1.0), "the smallest");
    assert_eq!(metric.max, Some(4.0), "the largest");

    let metrics = storage
        .otel_metrics(org(), Some("rpc.server.duration"), 10)
        .unwrap();
    assert_eq!(metrics.len(), 1, "one point");
    let metric = &metrics[0];
    assert_eq!(metric.kind, "exponential_histogram");
    assert_eq!(metric.aggregation_temporality.as_deref(), Some("delta"));
    assert_eq!(metric.scale, Some(3), "the scale");
    assert_eq!(metric.zero_count, Some(1), "the zeroes");
    assert_eq!(metric.buckets.get("0"), Some(&1.0), "the first bucket");
    assert_eq!(metric.buckets.get("1"), Some(&1.0), "the second bucket");

    let metrics = storage
        .otel_metrics(org(), Some("http.server.request.duration"), 10)
        .unwrap();
    assert_eq!(metrics.len(), 1, "one point");
    let metric = &metrics[0];
    assert_eq!(metric.kind, "summary");
    assert_eq!(metric.quantiles.get("0.5"), Some(&2.0), "the median");
    assert_eq!(metric.quantiles.get("0.99"), Some(&4.0), "the ninety-ninth");
}

/// **The exemplars, the event's name and the dropped counts are kept** ⇒ ⇒ —
/// the link between a metric and a trace, and the signs that the data is not
/// whole ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn the_exemplars_and_the_counts_are_kept(storage: &dyn Storage) {
    let metrics = storage
        .otel_metrics(org(), Some("checkout.server.duration"), 10)
        .unwrap();
    assert_eq!(metrics.len(), 1, "one point");
    let exemplars = metrics[0].exemplars.as_deref().unwrap_or("[]");
    assert!(
        exemplars.contains("00000000000000000000000000000001"),
        "the exemplar names its trace: {exemplars}"
    );
    assert!(
        exemplars.contains("/checkout"),
        "the exemplar keeps its attributes: {exemplars}"
    );

    let logs = storage.otel_log_page(&{
        let mut query = window(T0, T0 + 10 * MINUTE);
        query.trace_id = Some("00000000000000000000000000000001".to_string());
        query
    }).unwrap();
    assert!(!logs.is_empty(), "the record is there");
    assert_eq!(
        logs[0].event_name.as_deref(),
        Some("checkout.finished"),
        "the event's name"
    );
    assert_eq!(logs[0].dropped_attributes_count, Some(2), "the dropped count");

    let resources = storage.otel_resources(org()).unwrap();
    let resource = resources
        .iter()
        .find(|one| {
            one.attributes
                .string
                .get("service.name")
                .map(String::as_str)
                == Some("checkout")
        })
        .expect("the checkout resource");
    assert_eq!(
        resource.dropped_attributes_count,
        Some(3),
        "the resource's dropped count"
    );
}

/// **The spans are the chain** — the trace's spans, the earliest first.
///
/// ⇒ ⇒ **A span is a fact of its own** ⇒ ⇒ — it has a name, a kind, a parent
/// and two moments ⇒ ⇒ ⇒ — and the log record is a different thing ⇒ ⇒ ⇒.
fn the_spans_are_the_spans(storage: &dyn Storage) {
    let mut query = window(T0 - MINUTE, T0 + 2 * MINUTE);
    query.trace_id = Some(TRACE.to_string());
    let rows = storage.otel_span_page(&query).unwrap();
    assert_eq!(rows.len(), 3, "the trace has three spans");
    // **The earliest is first** ⇒ ⇒ — the chain is read in the order it
    // happened ⇒ ⇒ ⇒.
    assert_eq!(rows[0].name, "POST /checkout");
    assert_eq!(rows[1].name, "checkout-api.charge");
    assert_eq!(rows[2].name, "payment-gateway.charge");
    // **The parent** ⇒ ⇒ — and the root has none ⇒ ⇒ ⇒.
    assert_eq!(rows[0].parent_span_id, None);
    assert_eq!(rows[1].parent_span_id.as_deref(), Some("0000000000000001"));
    assert_eq!(rows[2].parent_span_id.as_deref(), Some("0000000000000002"));
    // **The kind** ⇒ ⇒ — OTel's own name for the number ⇒ ⇒ ⇒.
    assert_eq!(rows[0].kind, "server");
    assert_eq!(rows[1].kind, "client");
    assert_eq!(rows[2].kind, "server");
    // **The two moments** ⇒ ⇒ — and the duration is the difference ⇒ ⇒ ⇒.
    assert_eq!(rows[0].start_timestamp, T0);
    assert_eq!(rows[0].end_timestamp, Some(T0 + 50_000_000));
    assert_eq!(rows[2].end_timestamp.unwrap() - rows[2].start_timestamp, 30_000_000);
    // **The status** ⇒ ⇒ — OTel's own number ⇒ ⇒ ⇒.
    assert_eq!(rows[0].status_code, Some(2));
    assert_eq!(rows[2].status_code, Some(1));
    // **The attributes** ⇒ ⇒ — in the text map ⇒ ⇒ ⇒.
    assert_eq!(
        rows[2].attributes.string.get("http.route").map(String::as_str),
        Some("/pay")
    );
    // **The other trace is not here** ⇒ ⇒ — the filter is the trace's id ⇒
    // ⇒ ⇒.
    let mut all = window(T0 - MINUTE, T0 + 2 * MINUTE);
    all.limit = 100;
    assert_eq!(storage.otel_span_page(&all).unwrap().len(), 4);
}

/// **The profiles are the profiles** — the profile's own fields survive the
/// write and the read, in every engine.
///
/// ⇒ ⇒ **A profile is a fact of its own** ⇒ ⇒ — the id, the moment, the
/// duration, the samples and the payload are its own ⇒ ⇒ ⇒ — and the four
/// engines say the same thing about it ⇒ ⇒ ⇒.
fn the_profiles_are_the_profiles(storage: &dyn Storage) {
    let mut query = window(T0 - MINUTE, T0 + 2 * MINUTE);
    query.limit = 100;
    let rows = storage.otel_profiles(&query).unwrap();
    assert_eq!(rows.len(), 2, "two profiles");
    // **The newest is first** ⇒ ⇒ — the page is the same shape as the log
    // page's ⇒ ⇒ ⇒.
    assert_eq!(rows[0].start_timestamp, T0);
    assert_eq!(rows[1].start_timestamp, T0 - 30_000_000_000);
    let profile = &rows[0];
    // **The id** ⇒ ⇒ — the hex of OTel's sixteen bytes ⇒ ⇒ ⇒.
    assert_eq!(profile.profile_id, "00".repeat(16));
    // **The scope** ⇒ ⇒ ⇒.
    assert_eq!(profile.scope_name.as_deref(), Some("sumimi"));
    // **The duration and the period** ⇒ ⇒ ⇒.
    assert_eq!(profile.duration_nanos, Some(5_000_000_000));
    assert_eq!(profile.period, Some(10_000_000));
    // **The period's kind** ⇒ ⇒ — the strings it points at, made whole ⇒ ⇒
    // ⇒.
    let period_type = profile.period_type.as_deref().unwrap();
    assert!(period_type.contains("cpu"), "the period's type: {period_type}");
    assert!(
        period_type.contains("nanoseconds"),
        "the period's unit: {period_type}"
    );
    // **The comment** ⇒ ⇒ — the string it points at ⇒ ⇒ ⇒.
    assert_eq!(
        profile.comment.as_deref(),
        Some(r#"["the hot path"]"#),
        "the comment is the string it points at"
    );
    // **The kinds of the samples** ⇒ ⇒ ⇒.
    let sample_type = profile.sample_type.as_deref().unwrap();
    assert!(
        sample_type.contains("cpu"),
        "the sample's type is made whole: {sample_type}"
    );
    // **The samples** ⇒ ⇒ — the values they carry ⇒ ⇒ ⇒.
    let sample = profile.sample.as_deref().unwrap();
    assert!(sample.contains("1200"), "the sample keeps its values: {sample}");
    // **The tables** ⇒ ⇒ — the dictionary the samples point into ⇒ ⇒ ⇒.
    let tables = profile.profile_tables.as_deref().unwrap();
    assert!(
        tables.contains("the hot path"),
        "the profile keeps its own tables: {tables}"
    );
    // **The payload the producer sent** ⇒ ⇒ ⇒.
    assert_eq!(profile.original_payload_format.as_deref(), Some("pprof"));
    assert_eq!(profile.original_payload.as_deref(), Some("CAE="));
    // **What the exporter dropped** ⇒ ⇒ ⇒.
    assert_eq!(profile.dropped_attributes_count, Some(2));
    // **The attributes** ⇒ ⇒ — in the text map ⇒ ⇒ ⇒.
    assert_eq!(
        profile.attributes.string.get("profile.name").map(String::as_str),
        Some("checkout")
    );
}

// --------------------------------------------------------------------------------------
// The engines
// --------------------------------------------------------------------------------------

/// **Write the data into a backend.**
fn fill(storage: &dyn Storage) {
    let request = logs_request(&records());
    let (resources, logs) = otel::logs_of(&request).unwrap();
    storage.write_otel(org(), &resources, &logs, &[], &[], &[]).unwrap();

    let request = metrics_request(&points());
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    storage.write_otel(org(), &resources, &[], &metrics, &[], &[]).unwrap();

    let request = histogram_request("checkout", T0 + 5_000_000_000, 4, 10.0, 1.0, 4.0);
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    storage.write_otel(org(), &resources, &[], &metrics, &[], &[]).unwrap();

    let request = traces_request(&spans());
    let (resources, spans) = otel::spans_of(&request).unwrap();
    storage.write_otel(org(), &resources, &[], &[], &spans, &[]).unwrap();

    let request = facts_request("checkout", T0 + 5_000_000_000);
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    storage.write_otel(org(), &resources, &[], &metrics, &[], &[]).unwrap();

    let request = profiles_request(&[(
        "checkout",
        vec![(T0, 5_000_000_000), (T0 - 30_000_000_000, 4_000_000_000)],
    )]);
    let (resources, profiles) = otel::profiles_of(&request).unwrap();
    storage.write_otel(org(), &resources, &[], &[], &[], &profiles).unwrap();
}

/// **The rows move to the cold tier, and the numbers do not.**
///
/// ⇒ ⇒ **The old rows leave the hot file** ⇒ ⇒ — they become Parquet shards
/// beside it ⇒ ⇒ — and the report reads the hot rows and the shards as one
/// table ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The engines that have no cold tier do nothing** ⇒ ⇒ — the rows stay
/// where they are ⇒ ⇒ — and the numbers are the same either way ⇒ ⇒ ⇒.
fn the_cold_tier_does_not_change_the_numbers(storage: &dyn Storage) {
    let query = window(T0, T0 + 10 * MINUTE);
    let before = storage.otel_overview(&query).unwrap();
    let logs_before = storage.otel_log_page(&query).unwrap();
    let metrics_before = storage.otel_metric_names(&query).unwrap();

    // **The cold tier's turn** — the days that are due become shards, and
    // the hot rows go once the shard has been read back.
    let sealed = storage.seal_cold(0).unwrap();
    for (tree, day) in &sealed.days {
        storage.finish_cold(tree, *day, &sealed.shards).unwrap();
    }

    // **The numbers are the same** ⇒ ⇒ — the rows moved, the answers did not
    // ⇒ ⇒ ⇒.
    let after = storage.otel_overview(&query).unwrap();
    assert_eq!(
        after.totals(),
        before.totals(),
        "the counts do not change when the rows move to the cold tier"
    );
    let logs_after = storage.otel_log_page(&query).unwrap();
    assert_eq!(
        logs_after.len(),
        logs_before.len(),
        "no record is lost and none is counted twice"
    );
    let metrics_after = storage.otel_metric_names(&query).unwrap();
    assert_eq!(
        metrics_after.len(),
        metrics_before.len(),
        "the metric names do not change"
    );

    // **The pages still walk** ⇒ ⇒ — the cursor is a moment, and the records
    // are the same ones ⇒ ⇒ ⇒ — so no record is on two pages and none is
    // missed ⇒ ⇒ ⇒.
    let mut query = window(T0, T0 + 10 * MINUTE);
    query.limit = 3;
    let first = storage.otel_log_page(&query).unwrap();
    assert_eq!(first.len(), 3, "the first page has three records");
    let mut seen: Vec<i64> = first.iter().map(|log| log.timestamp).collect();
    let mut cursor = first.last().unwrap().timestamp;
    let mut pages = 1;
    while seen.len() < 8 && pages < 5 {
        let mut query = window(T0, T0 + 10 * MINUTE);
        query.limit = 3;
        query.before_nanos = Some(cursor);
        let page = storage.otel_log_page(&query).unwrap();
        if page.is_empty() {
            break;
        }
        pages += 1;
        for log in &page {
            assert!(
                !seen.contains(&log.timestamp),
                "the record at {} is not on two pages",
                log.timestamp
            );
            assert!(log.timestamp < cursor, "the page is older than the cursor");
            seen.push(log.timestamp);
        }
        cursor = page.last().unwrap().timestamp;
    }
    assert_eq!(pages, 3, "eight records make three pages of three");
    assert_eq!(seen.len(), 8, "every record was on exactly one page");
}

/// **Run every check against one backend.**
fn check(storage: &dyn Storage) {
    fill(storage);
    the_counts_are_the_counts(storage);
    the_window_keeps_the_rest_out(storage);
    the_severity_filter_keeps_the_rest_out(storage);
    the_text_filter_keeps_the_rest_out(storage);
    the_resource_filter_takes_a_list(storage);
    the_cursor_pages(storage);
    the_series_is_the_series(storage);
    the_histogram_says_what_it_holds(storage);
    the_metric_names(storage);
    the_metric_keeps_its_facts(storage);
    the_exemplars_and_the_counts_are_kept(storage);
    the_spans_are_the_spans(storage);
    the_profiles_are_the_profiles(storage);
    the_cold_tier_does_not_change_the_numbers(storage);
}

/// **A temporary directory** — each backend has a file of its own in it.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-otel-query-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **DuckDB answers the numbers.**
#[test]
fn duckdb_answers_the_numbers() {
    let dir = temp_dir("duckdb");
    let db = Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();
    check(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **SQLite answers the numbers.**
#[test]
fn sqlite_answers_the_numbers() {
    let dir = temp_dir("sqlite");
    let backend = SqliteBackend::open(&dir.join("sumimi.sqlite")).unwrap();
    check(&backend);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **PostgreSQL answers the numbers** — when the server is there.
///
/// The connection comes from `SUMIMI_TEST_PG`; without it the test says so
/// and passes — a missing server is not a failure, but it is never silent.
#[test]
fn postgres_answers_the_numbers() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let backend = sumimi_service::postgres::PostgresBackend::connect(&url).unwrap();
    check(&backend);
}

/// **ClickHouse answers the numbers** — when the server is there.
///
/// The server comes from `SUMIMI_TEST_CLICKHOUSE` (its HTTP interface).
#[test]
fn clickhouse_answers_the_numbers() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!("sumimi-otel-query-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = sumimi_service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_otel_query",
        &dir,
        None,
        None,
    )
    .unwrap();
    check(&backend);
}

// --------------------------------------------------------------------------------------
// The endpoints
// --------------------------------------------------------------------------------------

/// **The endpoints answer** — the overview, the page of logs, the series and
/// the names of the metrics.
///
/// ⇒ ⇒ **The answers are the shape the dashboard reads** ⇒ ⇒ — and the
/// numbers are the ones the storage gave ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoints_answer() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = temp_dir("api");
    let path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(Db::open(&path, "256MB").unwrap());

    let mut config = sumimi_service::config::Config::from_env_and_flags(
        sumimi_service::config::Paths::new(
            Some(dir.clone()),
            Some(path.clone()),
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

    let (writer, _handle) = sumimi_service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    let instance = std::sync::Arc::new(
        sumimi_service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    let org = sumimi_service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin")
        .unwrap();

    // **The telemetry of the instance's own org** ⇒ ⇒ — the endpoint reads
    // the org of the caller ⇒ ⇒ ⇒.
    let request = logs_request(&records());
    let (resources, logs) = otel::logs_of(&request).unwrap();
    db.write_otel(&org, &resources, &logs, &[], &[], &[]).unwrap();
    let request = metrics_request(&points());
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    db.write_otel(&org, &resources, &[], &metrics, &[], &[]).unwrap();
    let request = traces_request(&spans());
    let (resources, spans) = otel::spans_of(&request).unwrap();
    db.write_otel(&org, &resources, &[], &[], &spans, &[]).unwrap();

    let state = sumimi_service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi_service::api::router(state);
    let token = sumimi_service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    // **The window** — the first two minutes, in milliseconds.
    let start = T0 / 1_000_000;
    let end = (T0 + 2 * MINUTE) / 1_000_000;

    // --- the overview ---
    let request = Request::builder()
        .uri(format!(
            "/api/otel/overview?startAt={start}&endAt={end}&bucket=60000"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(answer["window"]["start"], serde_json::json!(start), "the window");
    assert_eq!(answer["window"]["end"], serde_json::json!(end));
    assert_eq!(answer["bucket"], serde_json::json!(60_000), "the bucket");
    assert_eq!(answer["totals"]["logs"], serde_json::json!(7), "the records");
    assert_eq!(answer["totals"]["errors"], serde_json::json!(3), "the errors");
    assert_eq!(answer["totals"]["resources"], serde_json::json!(2), "the resources");
    let resources = answer["byResource"].as_array().unwrap();
    assert_eq!(resources.len(), 2, "two resources");
    assert!(resources[0]["buckets"].is_array(), "the buckets are there");
    assert_eq!(answer["bySeverity"].as_array().unwrap().len(), 4, "four severities");

    // --- the page of logs ---
    let request = Request::builder()
        .uri(format!(
            "/api/otel/logs?startAt={start}&endAt={end}&limit=3"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let logs = answer["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 3, "three records on the page");
    // **The cursor is text** ⇒ ⇒ — it is a moment in nanoseconds ⇒ ⇒ ⇒ —
    // and so is the moment it points at ⇒ ⇒ ⇒ ⇒.
    assert!(answer["next"].is_string(), "the cursor is there");
    let cursor = answer["next"].as_str().unwrap().to_string();
    assert_eq!(
        cursor,
        logs[2]["timestamp"].as_str().unwrap(),
        "it is the last row's moment"
    );

    // **The next page starts where the first one ended.**
    let request = Request::builder()
        .uri(format!(
            "/api/otel/logs?startAt={start}&endAt={end}&limit=3&before={cursor}"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let page = answer["logs"].as_array().unwrap();
    assert_eq!(page.len(), 3, "the next page has three records");
    for log in page {
        assert!(
            log["timestamp"].as_str().unwrap() < cursor.as_str(),
            "the record is older than the cursor"
        );
    }

    // **The severity and the text narrow the page.**
    let request = Request::builder()
        .uri(format!(
            "/api/otel/logs?startAt={start}&endAt={end}&severities=17,18,19,20,21,22,23,24"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let logs = answer["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 3, "only the errors are left");
    for log in logs {
        assert!(log["severity_number"].as_i64().unwrap() >= 17, "it is an error");
    }

    let request = Request::builder()
        .uri(format!("/api/otel/logs?startAt={start}&endAt={end}&q=PAYMENT"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        answer["logs"].as_array().unwrap().len(),
        2,
        "the two records that talk about the payment"
    );

    // --- the spans of one trace ---
    let request = Request::builder()
        .uri(format!("/api/otel/spans?trace={TRACE}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let spans = answer["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 3, "the trace has three spans");
    assert_eq!(spans[0]["name"], serde_json::json!("POST /checkout"));
    assert_eq!(spans[0]["kind"], serde_json::json!("server"));
    assert_eq!(spans[1]["parent_span_id"], serde_json::json!("0000000000000001"));
    // **The moments are text** ⇒ ⇒ — the nanoseconds do not fit in a JSON
    // number ⇒ ⇒ ⇒.
    assert!(spans[0]["start_timestamp"].is_string(), "the moment");
    assert_eq!(
        spans[0]["start_timestamp"].as_str().unwrap(),
        T0.to_string()
    );


    // --- a body that comes gzipped ---
    //
    // ⇒ ⇒ **The standard says a server must take gzip** ⇒ ⇒ — and a
    // collector with a big batch sends it that way ⇒ ⇒ ⇒ — so the same
    // payload, compressed, has to land the same rows ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let payload = serde_json::json!({
        "resourceLogs": [{
            "resource": {"attributes": [
                {"key": "service.name", "value": {"stringValue": "gzip-check"}}
            ]},
            "scopeLogs": [{"scope": {"name": "sumimi"}, "logRecords": [
                {
                    "timeUnixNano": T0.to_string(),
                    "severityNumber": 9,
                    "severityText": "INFO",
                    "body": {"stringValue": "a gzipped record"}
                }
            ]}],
        }]
    });
    let payload = serde_json::to_vec(&payload).unwrap();
    let mut gzipped = Vec::new();
    {
        use std::io::Write;
        let mut encoder = flate2::write::GzEncoder::new(&mut gzipped, flate2::Compression::default());
        encoder.write_all(&payload).unwrap();
        encoder.finish().unwrap();
    }
    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("content-encoding", "gzip")
        .body(Body::from(gzipped))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "the gzipped body is taken");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(answer["partialSuccess"].is_object(), "the answer is the standard's");

    // --- the profiles receiver ---
    //
    // ⇒ ⇒ **The path is the standard's own** ⇒ ⇒ — the development path of
    // the Alpha signal ⇒ ⇒ ⇒ — and the answer is the standard's answer ⇒ ⇒
    // ⇒.
    let payload = serde_json::json!({
        "resourceProfiles": [{
            "resource": {"attributes": [
                {"key": "service.name", "value": {"stringValue": "checkout"}}
            ]},
            "scopeProfiles": [{"scope": {"name": "sumimi"}, "profiles": [{
                "profileId": "AAAAAAAAAAAAAAAAAAAAAA==",
                "timeNanos": T0.to_string(),
                "durationNanos": "5000000000",
                "stringTable": ["", "cpu", "nanoseconds"],
                "sampleType": [{"typeStrindex": 1, "unitStrindex": 2}],
                "sample": [{"locationsLength": 1, "value": ["1200"]}],
                "attributes": [
                    {"key": "profile.name", "value": {"stringValue": "checkout"}}
                ],
            }]}],
        }]
    });
    let request = Request::builder()
        .method("POST")
        .uri("/v1development/profiles")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&payload).unwrap()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "the profiles are taken");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(answer["partialSuccess"].is_object(), "the answer is the standard's");

    // --- the page of profiles ---
    let request = Request::builder()
        .uri(format!("/api/otel/profiles?startAt={start}&endAt={end}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let profiles = answer["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 1, "the profile is there");
    assert_eq!(profiles[0]["profile_id"], serde_json::json!("00".repeat(16)));
    // **The moment is text** ⇒ ⇒ — the nanoseconds do not fit in a JSON
    // number ⇒ ⇒ ⇒.
    assert_eq!(
        profiles[0]["start_timestamp"].as_str().unwrap(),
        T0.to_string()
    );

    // --- the extent ---
    let request = Request::builder()
        .uri("/api/otel/extent")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    // **The first and the last of the records** ⇒ ⇒ — and the moments are
    // text ⇒ ⇒ (the nanoseconds do not fit in a JSON number) ⇒ ⇒ ⇒.
    assert_eq!(answer["start"].as_str().unwrap(), T0.to_string());
    assert_eq!(answer["end"].as_str().unwrap(), (T0 + 130_000_000_000).to_string());

    // --- the series ---
    let request = Request::builder()
        .uri(format!(
            "/api/otel/series?startAt={start}&endAt={end}&bucket=60000&name=http.server.duration&groupBy=http.route"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["name"], serde_json::json!("http.server.duration"));
    assert_eq!(answer["kind"], serde_json::json!("gauge"));
    assert_eq!(answer["unit"], serde_json::json!("ms"));
    let series = answer["series"].as_array().unwrap();
    assert_eq!(series.len(), 3, "three series");
    assert!(series[0]["key"].as_str().unwrap().starts_with("http.route="));
    let buckets = series[0]["buckets"].as_array().unwrap();
    // **The bucket's moment is text** ⇒ ⇒ — the nanoseconds do not fit in a
    // JSON number ⇒ ⇒ ⇒.
    assert!(buckets[0]["at"].is_string(), "the bucket's moment");
    assert!(buckets[0]["count"].is_i64(), "the bucket's count");
    assert!(buckets[0]["sum"].is_f64(), "the bucket's total");

    // --- the names of the metrics ---
    let request = Request::builder()
        .uri(format!("/api/otel/metric-names?startAt={start}&endAt={end}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let names = answer["names"].as_array().unwrap();
    assert_eq!(names.len(), 1, "one metric in the window");
    assert_eq!(names[0]["name"], serde_json::json!("http.server.duration"));
    assert_eq!(names[0]["points"], serde_json::json!(4), "its four points");
    assert_eq!(names[0]["resources"], serde_json::json!(2), "and its two resources");

    writer.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
