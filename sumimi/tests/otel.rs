
//! The telemetry — **the OTLP payload in, the rows out**.
//!
//! The wire shape is OpenTelemetry's own ⇒ ⇒ — the OTLP/HTTP JSON encoding
//! ⇒ ⇒ — and the rows land in the tables of the schema ⇒ ⇒ ⇒.
//!
//! These tests are about the two things that can go wrong: the **names** (the
//! attributes are OTel's, and the well-known ones become columns of their
//! own) and the **moments** (the timestamps are nanoseconds, and the web's
//! are microseconds — the two are not to be confused).

use sumimi::service::otel::{self, ExportLogsRequest, ExportMetricsRequest, ExportProfilesRequest};
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;

/// **The org the telemetry belongs to** — the tests' own.
const ORG: &str = "test-org";

/// A unique temporary database path.
fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-otel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// **A log payload, in OTel's own JSON.**
const LOGS: &str = r#"{
  "resourceLogs": [{
    "resource": {
      "attributes": [
        {"key": "service.name", "value": {"stringValue": "checkout"}},
        {"key": "service.namespace", "value": {"stringValue": "shop"}},
        {"key": "service.instance.id", "value": {"stringValue": "abc-1"}},
        {"key": "host.name", "value": {"stringValue": "node-3"}},
        {"key": "host.arch", "value": {"stringValue": "arm64"}},
        {"key": "process.pid", "value": {"intValue": "4242"}}
      ],
      "schemaUrl": "https://opentelemetry.io/schemas/1.21.0"
    },
    "scopeLogs": [{
      "scope": {"name": "sumimi", "version": "0.14.0"},
      "logRecords": [{
        "timeUnixNano": "1794000000000000000",
        "observedTimeUnixNano": "1794000000000000001",
        "severityNumber": 9,
        "severityText": "INFO",
        "body": {"stringValue": "the order went through"},
        "attributes": [
          {"key": "http.method", "value": {"stringValue": "POST"}},
          {"key": "http.status_code", "value": {"intValue": "200"}},
          {"key": "state", "value": {"stringValue": "paid"}},
          {"key": "state_from", "value": {"stringValue": "placed"}},
          {"key": "comment", "value": {"stringValue": "the customer paid"}}
        ],
        "traceId": "5b8efff798038103d269b633813fc60c",
        "spanId": "eee19b7ec3c1b174",
        "flags": 1
      }]
    }]
  }]
}"#;

/// **A metric payload, in OTel's own JSON.**
const METRICS: &str = r#"{
  "resourceMetrics": [{
    "resource": {
      "attributes": [
        {"key": "service.name", "value": {"stringValue": "checkout"}},
        {"key": "host.name", "value": {"stringValue": "node-3"}}
      ]
    },
    "scopeMetrics": [{
      "scope": {"name": "sumimi"},
      "metrics": [{
        "name": "http.server.duration",
        "unit": "ms",
        "gauge": {"dataPoints": [{
          "timeUnixNano": "1794000000000000000",
          "asDouble": 12.5,
          "attributes": [{"key": "http.route", "value": {"stringValue": "/checkout"}}]
        }]}
      }, {
        "name": "http.requests",
        "unit": "1",
        "sum": {"isMonotonic": true, "dataPoints": [{
          "timeUnixNano": "1794000000000000000",
          "asInt": "42",
          "attributes": [{"key": "http.route", "value": {"stringValue": "/checkout"}}]
        }]}
      }]
    }]
  }]
}"#;

/// **A profiles payload, in OTel's own JSON** ⇒ ⇒ — the development path's
/// own shape ⇒ ⇒ ⇒.
const PROFILES: &str = r#"{
  "resourceProfiles": [{
    "resource": {
      "attributes": [
        {"key": "service.name", "value": {"stringValue": "checkout"}},
        {"key": "host.name", "value": {"stringValue": "node-3"}}
      ]
    },
    "scopeProfiles": [{
      "scope": {"name": "sumimi", "version": "0.14.0"},
      "profiles": [{
        "profileId": "AAAAAAAAAAAAAAAAAAAAAA==",
        "timeNanos": "1794000000000000000",
        "durationNanos": "5000000000",
        "periodType": {"typeStrindex": 1, "unitStrindex": 2},
        "period": "10000000",
        "commentStrindices": [3],
        "stringTable": ["", "cpu", "nanoseconds", "the hot path"],
        "sampleType": [{"typeStrindex": 1, "unitStrindex": 2}],
        "sample": [{
          "locationsStartIndex": 0,
          "locationsLength": 1,
          "value": ["1200"],
          "attributeIndices": [0]
        }],
        "attributeTable": [
          {"key": "thread.name", "value": {"stringValue": "worker-3"}}
        ],
        "attributes": [
          {"key": "profile.name", "value": {"stringValue": "checkout"}}
        ],
        "droppedAttributesCount": 2,
        "originalPayloadFormat": "pprof",
        "originalPayload": "CAE="
      }]
    }]
  }]
}"#;

/// **A profiles payload becomes rows** ⇒ ⇒ — the profile's own fields are
/// kept ⇒ ⇒ ⇒ — and the samples are one column of JSON ⇒ ⇒ ⇒.
#[test]
fn an_otlp_profiles_payload_becomes_rows() {
    let path = temp_db("profiles");
    let db = Db::open(&path, "256MB").unwrap();

    let request: ExportProfilesRequest = serde_json::from_str(PROFILES).unwrap();
    let (resources, profiles) = otel::profiles_of(&request).unwrap();
    assert_eq!(resources.len(), 1, "one resource");
    assert_eq!(profiles.len(), 1, "one profile");

    db.write_otel(ORG, &resources, &[], &[], &[], &profiles).unwrap();

    let query = sumimi::service::otel::OtelQuery::new(ORG, 0, i64::MAX / 4, 60_000_000_000);
    let rows = db.otel_profiles(&query).unwrap();
    assert_eq!(rows.len(), 1, "the profile came back");
    let profile = &rows[0];
    // **The id is hex** — the same spelling the trace's ids use.
    assert_eq!(profile.profile_id, "00".repeat(16));
    // **The moments** — nanoseconds.
    assert_eq!(profile.start_timestamp, 1_794_000_000_000_000_000);
    assert_eq!(profile.duration_nanos, Some(5_000_000_000));
    // **The period** — the kind and the count.
    assert_eq!(profile.period, Some(10_000_000));
    assert!(profile.period_type.as_deref().unwrap().contains("cpu"));
    // **The comment** — the string it points at.
    assert_eq!(
        profile.comment.as_deref(),
        Some(r#"["the hot path"]"#)
    );
    // **The samples** — one column of JSON.
    assert!(profile.sample.as_deref().unwrap().contains("1200"));
    // **The payload the producer sent**.
    assert_eq!(profile.original_payload_format.as_deref(), Some("pprof"));
    assert_eq!(profile.original_payload.as_deref(), Some("CAE="));
    // **The attributes** — in the text map.
    assert_eq!(
        profile.attributes.string.get("profile.name").map(String::as_str),
        Some("checkout")
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// **A log payload becomes rows** — the names are OTel's, the moments are
/// nanoseconds, and the state machine's bones and skin have their columns.
#[test]
fn an_otlp_log_payload_becomes_rows() {
    let path = temp_db("logs");
    let db = Db::open(&path, "256MB").unwrap();

    let request: ExportLogsRequest = serde_json::from_str(LOGS).unwrap();
    let (resources, logs) = otel::logs_of(&request).unwrap();
    assert_eq!(resources.len(), 1, "one resource");
    assert_eq!(logs.len(), 1, "one log record");

    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();

    // **The record is there** — with its moments, its severity and its body.
    let read = db.otel_logs(ORG, 10).unwrap();
    assert_eq!(read.len(), 1, "the record came back");
    let record = &read[0];
    assert_eq!(record.timestamp, 1_794_000_000_000_000_000, "nanoseconds");
    assert_eq!(record.observed_timestamp, Some(1_794_000_000_000_000_001));
    assert_eq!(record.severity_number, Some(9));
    assert_eq!(record.severity_text.as_deref(), Some("INFO"));
    assert_eq!(record.body.as_deref(), Some("the order went through"));
    assert_eq!(record.scope_name.as_deref(), Some("sumimi"));
    assert_eq!(record.scope_version.as_deref(), Some("0.14.0"));

    // **The trace and the span** — hex, as OTel's ids are.
    assert_eq!(
        record.trace_id.as_deref(),
        Some("5b8efff798038103d269b633813fc60c")
    );
    assert_eq!(record.span_id.as_deref(), Some("eee19b7ec3c1b174"));

    // **The attributes are in the maps** — under their dotted names.
    assert_eq!(
        record.attributes.string.get("http.method").map(String::as_str),
        Some("POST")
    );
    assert_eq!(
        record.attributes.number.get("http.status_code"),
        Some(&200.0)
    );

    // **The bones and the skin** — lifted out of the maps into their columns.
    assert_eq!(record.state.as_deref(), Some("paid"));
    assert_eq!(record.state_from.as_deref(), Some("placed"));
    assert_eq!(record.comment.as_deref(), Some("the customer paid"));
    assert!(
        !record.attributes.string.contains_key("state"),
        "the bones are not in the maps any more"
    );

    // **The resource is there** — with its kind and its well-known
    // attributes.
    let resources = db.otel_resources(ORG).unwrap();
    assert_eq!(resources.len(), 1, "the resource came back");
    let resource = &resources[0];
    assert_eq!(resource.kind, "host", "the host attributes make it a host");
    assert_eq!(
        resource.attributes.string.get("service.name").map(String::as_str),
        Some("checkout")
    );
    assert_eq!(
        resource.schema_url.as_deref(),
        Some("https://opentelemetry.io/schemas/1.21.0")
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// **The well-known attributes become columns of their own** — so a query
/// filters on a column and not on a map.
#[test]
fn the_well_known_attributes_become_columns() {
    let path = temp_db("known");
    let db = Db::open(&path, "256MB").unwrap();

    let request: ExportLogsRequest = serde_json::from_str(LOGS).unwrap();
    let (resources, logs) = otel::logs_of(&request).unwrap();
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();

    // **The host's own table** — the columns are the semantic conventions'.
    let alias = sumimi::service::db::org_alias(ORG);
    let rows: i64 = db
        .with_read(|conn| {
            Ok(conn.query_row(
                &format!("SELECT count(*) FROM {alias}.otel_host"),
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(rows, 1, "the host's row is there");

    let (host_name, arch): (Option<String>, Option<String>) = db
        .with_read(|conn| {
            Ok(conn.query_row(
                &format!("SELECT host_name, host_arch FROM {alias}.otel_host LIMIT 1"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(host_name.as_deref(), Some("node-3"), "host.name is a column");
    assert_eq!(arch.as_deref(), Some("arm64"), "host.arch is a column");

    // **A resource is often more than one kind** ⇒ ⇒ — the process's
    // attributes are in the process's own table ⇒ ⇒ ⇒.
    let pid: Option<i64> = db
        .with_read(|conn| {
            Ok(conn.query_row(
                &format!("SELECT process_pid FROM {alias}.otel_process LIMIT 1"),
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(pid, Some(4242), "the process's pid is a column");

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// **A metric payload becomes rows** — the kinds are OTel's, and a counter
/// says it is one.
#[test]
fn an_otlp_metric_payload_becomes_rows() {
    let path = temp_db("metrics");
    let db = Db::open(&path, "256MB").unwrap();

    let request: ExportMetricsRequest = serde_json::from_str(METRICS).unwrap();
    let (resources, metrics) = otel::metrics_of(&request).unwrap();
    assert_eq!(resources.len(), 1, "one resource");
    assert_eq!(metrics.len(), 2, "two points");

    db.write_otel(ORG, &resources, &[], &metrics, &[], &[]).unwrap();

    let read = db.otel_metrics(ORG, None, 10).unwrap();
    assert_eq!(read.len(), 2, "the points came back");

    // **The gauge.**
    let gauge = read
        .iter()
        .find(|metric| metric.kind == "gauge")
        .expect("the gauge");
    assert_eq!(gauge.name, "http.server.duration");
    assert_eq!(gauge.value, Some(12.5));
    assert_eq!(gauge.unit.as_deref(), Some("ms"));
    assert_eq!(gauge.timestamp, 1_794_000_000_000_000_000, "nanoseconds");

    // **The sum** — and it says it only goes up.
    let sum = read.iter().find(|metric| metric.kind == "sum").expect("the sum");
    assert_eq!(sum.name, "http.requests");
    assert_eq!(sum.value, Some(42.0));
    assert_eq!(sum.is_monotonic, Some(true));

    // **And the one metric is asked for by its name.**
    let one = db.otel_metrics(ORG, Some("http.server.duration"), 10).unwrap();
    assert_eq!(one.len(), 1, "one metric");
    assert_eq!(one[0].name, "http.server.duration");

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// **The same attributes are the same resource** — and different ones are not.
#[test]
fn the_resource_is_the_hash_of_its_attributes() {
    let first: ExportLogsRequest = serde_json::from_str(LOGS).unwrap();
    let second: ExportLogsRequest = serde_json::from_str(LOGS).unwrap();
    let (one, _) = otel::logs_of(&first).unwrap();
    let (two, _) = otel::logs_of(&second).unwrap();
    assert_eq!(
        one[0].resource_id, two[0].resource_id,
        "the same attributes are the same resource"
    );

    // **And another set of attributes is another resource.**
    let other = LOGS.replace("checkout", "basket");
    let third: ExportLogsRequest = serde_json::from_str(&other).unwrap();
    let (three, _) = otel::logs_of(&third).unwrap();
    assert_ne!(
        one[0].resource_id, three[0].resource_id,
        "other attributes are another resource"
    );
}

/// **The same resource, twice** — a collector sends it in every batch.
///
/// **The resource's id is the key** ⇒ ⇒ — so the second batch has to land on
/// the row the first one made ⇒ ⇒ and not make a second one ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ This is the case that broke the ingest: the kind tables' insert had
/// no upsert ⇒ ⇒ and the second batch hit the key ⇒ ⇒ ⇒.
#[test]
fn the_same_resource_twice() {
    let path = temp_db("twice");
    let db = Db::open(&path, "256MB").unwrap();

    let request: ExportLogsRequest = serde_json::from_str(LOGS).unwrap();
    let (resources, logs) = otel::logs_of(&request).unwrap();

    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();
    db.write_otel(ORG, &resources, &logs, &[], &[], &[])
        .expect("the second write must not fail");

    // **And the resource is still one** — the second write landed on the row
    // the first one made ⇒ ⇒ and did not make a second resource ⇒ ⇒ ⇒.
    let resources = db.otel_resources(ORG).unwrap();
    assert_eq!(resources.len(), 1, "one resource, not two");

    // **The records are two** ⇒ ⇒ — the logs are append only and nothing
    // deduplicates them ⇒ ⇒ ⇒.
    let read = db.otel_logs(ORG, 10).unwrap();
    assert_eq!(read.len(), 2, "the record was written twice");

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
