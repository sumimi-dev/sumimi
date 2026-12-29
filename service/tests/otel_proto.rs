//! The **OTLP protobuf encoding** — the wire a collector speaks by default.
//!
//! ⇒ ⇒ **The rows are the same rows** ⇒ ⇒ — whatever the encoding, the
//! records land in the same tables with the same values ⇒ ⇒ ⇒ — so the
//! tests here are about the *decoder*, and the payload is built by hand
//! ⇒ ⇒ (a hand-built payload pins the field numbers and the wire format
//! ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The bytes are the standard's** ⇒ ⇒ — the field numbers are the
//! ones in the proto files ⇒ ⇒ (`opentelemetry/proto/{common,logs,metrics,
//! trace,resource}/v1`) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use sumimi_service::otel_proto;

// --------------------------------------------------------------------------------------
// A tiny encoder — the other half of the wire
// --------------------------------------------------------------------------------------

fn varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// **The key of a field** ⇒ ⇒ — its number and its kind ⇒ ⇒ ⇒.
fn key(out: &mut Vec<u8>, number: u32, wire: u8) {
    varint(out, ((number as u64) << 3) | wire as u64);
}

/// **A length-delimited field** ⇒ ⇒ — a string, a message, a byte string ⇒ ⇒ ⇒.
fn bytes_field(out: &mut Vec<u8>, number: u32, body: &[u8]) {
    key(out, number, 2);
    varint(out, body.len() as u64);
    out.extend_from_slice(body);
}

/// **A string field** ⇒ ⇒.
fn string_field(out: &mut Vec<u8>, number: u32, text: &str) {
    bytes_field(out, number, text.as_bytes());
}

/// **A number field** ⇒ ⇒ — a varint on the wire ⇒ ⇒ ⇒.
fn number_field(out: &mut Vec<u8>, number: u32, value: u64) {
    key(out, number, 0);
    varint(out, value);
}

/// **A sixty-four bit number field** ⇒ ⇒ — the moments are these ⇒ ⇒ ⇒.
fn fixed64_field(out: &mut Vec<u8>, number: u32, value: u64) {
    key(out, number, 1);
    out.extend_from_slice(&value.to_le_bytes());
}

/// **A thirty-two bit number field** ⇒ ⇒.
fn fixed32_field(out: &mut Vec<u8>, number: u32, value: u32) {
    key(out, number, 5);
    out.extend_from_slice(&value.to_le_bytes());
}

/// **One attribute** ⇒ ⇒ — a name and a value ⇒ ⇒ ⇒.
fn attribute(name: &str, value: &str) -> Vec<u8> {
    let mut value_body = Vec::new();
    string_field(&mut value_body, 1, value);
    let mut out = Vec::new();
    string_field(&mut out, 1, name);
    bytes_field(&mut out, 2, &value_body);
    out
}

/// **A list of attributes** ⇒ ⇒.
fn attributes(list: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in list {
        bytes_field(&mut out, 1, &attribute(name, value));
    }
    out
}

/// **The moment the test is at** — nanoseconds.
const T0: u64 = 1_794_000_000_000_000_000;

// --------------------------------------------------------------------------------------
// The logs
// --------------------------------------------------------------------------------------

/// **One log record, protobuf and all** ⇒ ⇒ — the fields the test needs ⇒ ⇒ ⇒.
fn log_record() -> Vec<u8> {
    let mut out = Vec::new();
    fixed64_field(&mut out, 1, T0);
    number_field(&mut out, 2, 9);
    string_field(&mut out, 3, "INFO");
    // **The body** ⇒ ⇒ — a string inside an `AnyValue` ⇒ ⇒ ⇒.
    let mut body = Vec::new();
    string_field(&mut body, 1, "the order went through");
    bytes_field(&mut out, 5, &body);
    bytes_field(&mut out, 6, &attribute("http.route", "/checkout"));
    fixed32_field(&mut out, 8, 1);
    // **The trace and the span** ⇒ ⇒ — sixteen bytes and eight ⇒ ⇒ ⇒.
    bytes_field(&mut out, 9, &[0x0a; 16]);
    bytes_field(&mut out, 10, &[0x0b; 8]);
    // **A field the decoder does not know** ⇒ ⇒ — and the standard says a
    // reader must be able to skip it ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    number_field(&mut out, 99, 7);
    out
}

/// **The logs of one resource** ⇒ ⇒ — the shape a collector sends ⇒ ⇒ ⇒.
fn logs_request() -> Vec<u8> {
    let mut resource = Vec::new();
    bytes_field(&mut resource, 1, &attribute("service.name", "checkout"));
    bytes_field(&mut resource, 1, &attribute("host.name", "node-3"));

    let mut scope = Vec::new();
    string_field(&mut scope, 1, "sumimi");
    string_field(&mut scope, 2, "1.0.0");

    let mut scope_logs = Vec::new();
    bytes_field(&mut scope_logs, 1, &scope);
    bytes_field(&mut scope_logs, 2, &log_record());

    let mut resource_logs = Vec::new();
    bytes_field(&mut resource_logs, 1, &resource);
    bytes_field(&mut resource_logs, 2, &scope_logs);

    let mut out = Vec::new();
    bytes_field(&mut out, 1, &resource_logs);
    out
}

/// **The decoder reads the logs** ⇒ ⇒ — and the rows are the rows the JSON
/// path makes ⇒ ⇒ ⇒.
#[test]
fn the_logs_are_the_logs() {
    let (resources, logs) = otel_proto::logs_of_protobuf(&logs_request()).unwrap();
    assert_eq!(resources.len(), 1, "one resource");
    assert_eq!(logs.len(), 1, "one record");

    let log = &logs[0];
    assert_eq!(log.timestamp, T0 as i64, "the moment");
    assert_eq!(log.severity_number, Some(9), "the severity");
    assert_eq!(log.severity_text.as_deref(), Some("INFO"));
    assert_eq!(log.body.as_deref(), Some("the order went through"));
    assert_eq!(log.scope_name.as_deref(), Some("sumimi"));
    assert_eq!(log.scope_version.as_deref(), Some("1.0.0"));
    assert_eq!(log.flags, Some(1));
    // **The ids are hex** ⇒ ⇒ — sixteen bytes and eight ⇒ ⇒ ⇒.
    assert_eq!(log.trace_id.as_deref(), Some(&"0a".repeat(16)[..]));
    assert_eq!(log.span_id.as_deref(), Some(&"0b".repeat(8)[..]));
    // **The attributes are in the maps** ⇒ ⇒ ⇒.
    assert_eq!(
        log.attributes.string.get("http.route").map(String::as_str),
        Some("/checkout")
    );
    // **The resource is the one the JSON path would make** ⇒ ⇒ — the same
    // attributes, the same hash ⇒ ⇒ ⇒.
    let expected = sumimi_service::otel::Attributes::of(&[
        sumimi_service::otel::KeyValue {
            key: "service.name".to_string(),
            value: Some(sumimi_service::otel::AnyValue {
                string_value: Some("checkout".to_string()),
                ..Default::default()
            }),
        },
        sumimi_service::otel::KeyValue {
            key: "host.name".to_string(),
            value: Some(sumimi_service::otel::AnyValue {
                string_value: Some("node-3".to_string()),
                ..Default::default()
            }),
        },
    ]);
    assert_eq!(
        resources[0].resource_id,
        sumimi_service::otel::resource_id(&expected, None),
        "the resource is the same one"
    );
    assert_eq!(
        resources[0].known.get("service_name").map(String::as_str),
        Some("checkout"),
        "the service is typed into its own column"
    );
}

// --------------------------------------------------------------------------------------
// The metrics
// --------------------------------------------------------------------------------------

/// **One gauge point** ⇒ ⇒ — a moment and a value ⇒ ⇒ ⇒.
fn number_point() -> Vec<u8> {
    let mut out = Vec::new();
    fixed64_field(&mut out, 3, T0);
    // **The value is a double** ⇒ ⇒ — sixty-four bits, little-endian ⇒ ⇒ ⇒.
    key(&mut out, 4, 1);
    out.extend_from_slice(&12.5f64.to_le_bytes());
    bytes_field(&mut out, 7, &attribute("http.route", "/cart"));
    out
}

/// **The metrics of one resource** ⇒ ⇒.
fn metrics_request() -> Vec<u8> {
    let mut resource = Vec::new();
    bytes_field(&mut resource, 1, &attribute("service.name", "checkout"));

    let mut scope = Vec::new();
    string_field(&mut scope, 1, "sumimi");

    let mut gauge = Vec::new();
    bytes_field(&mut gauge, 1, &number_point());

    let mut metric = Vec::new();
    string_field(&mut metric, 1, "http.server.duration");
    string_field(&mut metric, 3, "ms");
    bytes_field(&mut metric, 5, &gauge);

    let mut scope_metrics = Vec::new();
    bytes_field(&mut scope_metrics, 1, &scope);
    bytes_field(&mut scope_metrics, 2, &metric);

    let mut resource_metrics = Vec::new();
    bytes_field(&mut resource_metrics, 1, &resource);
    bytes_field(&mut resource_metrics, 2, &scope_metrics);

    let mut out = Vec::new();
    bytes_field(&mut out, 1, &resource_metrics);
    out
}

/// **The decoder reads the metrics** ⇒ ⇒ — and the point is the point ⇒ ⇒ ⇒.
#[test]
fn the_metrics_are_the_metrics() {
    let (resources, metrics) = otel_proto::metrics_of_protobuf(&metrics_request()).unwrap();
    assert_eq!(resources.len(), 1);
    assert_eq!(metrics.len(), 1);
    let metric = &metrics[0];
    assert_eq!(metric.name, "http.server.duration");
    assert_eq!(metric.kind, "gauge");
    assert_eq!(metric.unit.as_deref(), Some("ms"));
    assert_eq!(metric.timestamp, T0 as i64);
    assert_eq!(metric.value, Some(12.5));
    assert_eq!(
        metric.attributes.string.get("http.route").map(String::as_str),
        Some("/cart")
    );
}

// --------------------------------------------------------------------------------------
// The traces
// --------------------------------------------------------------------------------------

/// **One span** ⇒ ⇒ — the ids, the two moments, the kind and the status ⇒ ⇒ ⇒.
fn span() -> Vec<u8> {
    let mut out = Vec::new();
    bytes_field(&mut out, 1, &[0x0a; 16]);
    bytes_field(&mut out, 2, &[0x0b; 8]);
    bytes_field(&mut out, 4, &[0x0c; 8]);
    string_field(&mut out, 5, "POST /checkout");
    number_field(&mut out, 6, 2);
    fixed64_field(&mut out, 7, T0);
    fixed64_field(&mut out, 8, T0 + 50_000_000);
    bytes_field(&mut out, 9, &attribute("http.route", "/checkout"));
    // **The status** ⇒ ⇒ — the error and its message ⇒ ⇒ ⇒.
    let mut status = Vec::new();
    string_field(&mut status, 2, "the payment failed");
    number_field(&mut status, 3, 2);
    bytes_field(&mut out, 15, &status);
    out
}

/// **The spans of one resource** ⇒ ⇒.
fn traces_request() -> Vec<u8> {
    let mut resource = Vec::new();
    bytes_field(&mut resource, 1, &attribute("service.name", "edge-gateway"));

    let mut scope = Vec::new();
    string_field(&mut scope, 1, "sumimi");

    let mut scope_spans = Vec::new();
    bytes_field(&mut scope_spans, 1, &scope);
    bytes_field(&mut scope_spans, 2, &span());

    let mut resource_spans = Vec::new();
    bytes_field(&mut resource_spans, 1, &resource);
    bytes_field(&mut resource_spans, 2, &scope_spans);

    let mut out = Vec::new();
    bytes_field(&mut out, 1, &resource_spans);
    out
}

/// **The decoder reads the spans** ⇒ ⇒ — and the span is the span ⇒ ⇒ ⇒.
#[test]
fn the_spans_are_the_spans() {
    let (resources, spans) = otel_proto::spans_of_protobuf(&traces_request()).unwrap();
    assert_eq!(resources.len(), 1);
    assert_eq!(spans.len(), 1);
    let span = &spans[0];
    assert_eq!(span.name, "POST /checkout");
    assert_eq!(span.kind, "server");
    assert_eq!(span.trace_id, "0a".repeat(16));
    assert_eq!(span.span_id, "0b".repeat(8));
    assert_eq!(span.parent_span_id.as_deref(), Some(&"0c".repeat(8)[..]));
    assert_eq!(span.start_timestamp, T0 as i64);
    assert_eq!(span.end_timestamp, Some(T0 as i64 + 50_000_000));
    assert_eq!(span.status_code, Some(2));
    assert_eq!(span.status_message.as_deref(), Some("the payment failed"));
}

// --------------------------------------------------------------------------------------
// The wire itself
// --------------------------------------------------------------------------------------

/// **A body that is not a message is refused** ⇒ ⇒ — and it says why ⇒ ⇒ ⇒.
#[test]
fn a_broken_body_is_refused() {
    // **A varint that runs past the end** ⇒ ⇒ ⇒.
    let broken = vec![0x08, 0xff, 0xff];
    assert!(otel_proto::logs_of_protobuf(&broken).is_err());
    // **A length that runs past the end** ⇒ ⇒ ⇒.
    let broken = vec![0x0a, 0x40, 0x01];
    assert!(otel_proto::logs_of_protobuf(&broken).is_err());
}

/// **An empty body is an empty answer** ⇒ ⇒ — and not an error ⇒ ⇒ ⇒.
#[test]
fn an_empty_body_is_empty() {
    let (resources, logs) = otel_proto::logs_of_protobuf(&[]).unwrap();
    assert!(resources.is_empty());
    assert!(logs.is_empty());
}
