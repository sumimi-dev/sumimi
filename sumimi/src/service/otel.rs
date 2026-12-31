//! The telemetry — **the OpenTelemetry data model**, as we take it in and as we
//! keep it.
//!
//! **The wire shape is OTel's own** — the OTLP/HTTP JSON encoding of the
//! `logs`, `metrics`, `traces` and `profiles` requests ⇒ ⇒ — and the rows
//! land in the tables of [`crate::service::schema`] ⇒ ⇒ ⇒.
//!
//! **The attributes are in three maps** — the same model the web's properties
//! have ⇒ ⇒ — and the key of a map is the **dotted name** the attribute came
//! with (`service.name`) ⇒ ⇒ ⇒.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::Deserialize;

/// The attributes of a resource or of a record — **OTel's own shape**.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyValue {
    /// The attribute's name — `service.name`, `http.method`, and the like.
    pub key: String,
    /// The value — one of the kinds OTel has.
    #[serde(default)]
    pub value: Option<AnyValue>,
}

/// **One value of an attribute** — the kinds OTel has.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnyValue {
    pub string_value: Option<String>,
    /// **The 64-bit integer** — the OTLP JSON encoding writes it as a string
    /// (the protobuf's int64 is a string in JSON) ⇒ ⇒ — and a number is read
    /// too ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64")]
    pub int_value: Option<i64>,
    pub double_value: Option<f64>,
    pub bool_value: Option<bool>,
    pub array_value: Option<ArrayValue>,
    pub kvlist_value: Option<KeyValueList>,
    /// The bytes — base64 on the wire.
    pub bytes_value: Option<String>,
}

/// The values of an array attribute.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrayValue {
    #[serde(default)]
    pub values: Vec<AnyValue>,
}

/// The values of a map attribute.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyValueList {
    #[serde(default)]
    pub values: Vec<KeyValue>,
}

/// **The resource** — the thing the telemetry is about.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub schema_url: Option<String>,
    /// **What the exporter dropped** ⇒ ⇒ — the attributes of the resource
    /// that did not make it ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<u32>,
}

/// **The scope** — the instrumentation that made the record.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub name: Option<String>,
    pub version: Option<String>,
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
}

/// **The OTLP logs request** — the JSON encoding of the protobuf.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportLogsRequest {
    #[serde(default)]
    pub resource_logs: Vec<ResourceLogs>,
}

/// The logs of one resource.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLogs {
    #[serde(default)]
    pub resource: Option<Resource>,
    #[serde(default)]
    pub scope_logs: Vec<ScopeLogs>,
    /// **The schema of the resource's attributes** ⇒ ⇒ — the standard keeps
    /// it here, on the group ⇒ ⇒ ⇒ — and the resource itself has no such
    /// field ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub schema_url: Option<String>,
}

/// The logs of one scope.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeLogs {
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub log_records: Vec<LogRecord>,
}

/// **One log record** — OTel's own log data model.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
    /// The moment — **nanoseconds, as a string** (the protobuf's 64-bit int is
    /// a string in the JSON encoding).
    pub time_unix_nano: Option<String>,
    pub observed_time_unix_nano: Option<String>,
    pub severity_number: Option<i32>,
    pub severity_text: Option<String>,
    #[serde(default)]
    pub body: Option<AnyValue>,
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    /// The trace id — base64 on the wire, hex in our column.
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
    pub flags: Option<u32>,
    /// **The event's name** ⇒ ⇒ — what the record is about, beside its body
    /// ⇒ ⇒ ⇒.
    pub event_name: Option<String>,
    /// **What the exporter dropped** ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<u32>,
}

/// **The OTLP metrics request** — the JSON encoding of the protobuf.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportMetricsRequest {
    #[serde(default)]
    pub resource_metrics: Vec<ResourceMetrics>,
}

/// The metrics of one resource.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResourceMetrics {
    #[serde(default)]
    pub resource: Option<Resource>,
    #[serde(default)]
    pub scope_metrics: Vec<ScopeMetrics>,
    /// **The schema of the resource's attributes** ⇒ ⇒ — the standard keeps
    /// it here, on the group ⇒ ⇒ ⇒.
    pub schema_url: Option<String>,
}

/// The metrics of one scope.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeMetrics {
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub metrics: Vec<Metric>,
}

/// **One metric** — the name, the kind, and the points.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Metric {
    pub name: String,
    pub description: Option<String>,
    pub unit: Option<String>,
    #[serde(default)]
    pub gauge: Option<Gauge>,
    #[serde(default)]
    pub sum: Option<Sum>,
    #[serde(default)]
    pub histogram: Option<Histogram>,
    #[serde(default)]
    pub exponential_histogram: Option<ExponentialHistogram>,
    #[serde(default)]
    pub summary: Option<Summary>,
}

/// A gauge — one number.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Gauge {
    #[serde(default)]
    pub data_points: Vec<NumberPoint>,
}

/// A sum — a counter or an up-down counter.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Sum {
    #[serde(default)]
    pub data_points: Vec<NumberPoint>,
    pub aggregation_temporality: Option<i32>,
    pub is_monotonic: Option<bool>,
}

/// One number of a gauge or a sum.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NumberPoint {
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub time_unix_nano: Option<String>,
    pub start_time_unix_nano: Option<String>,
    /// **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
    #[serde(default)]
    pub exemplars: Vec<Exemplar>,
    /// **The point's flags** ⇒ ⇒ — the first bit says the value was not
    /// recorded ⇒ ⇒ ⇒.
    pub flags: Option<u32>,
    pub as_double: Option<f64>,
    /// **The 64-bit integer** — a string on the wire ⇒ ⇒ (see
    /// [`AnyValue::int_value`]) ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64")]
    pub as_int: Option<i64>,
}

/// **A 64-bit integer that may be a string** — the OTLP JSON encoding's own
/// habit ⇒ ⇒.
fn int64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) => text.parse::<i64>().ok(),
        Some(serde_json::Value::Number(number)) => number.as_i64(),
        _ => None,
    })
}

/// **A 64-bit whole number that may be a string** — the same habit, for the
/// numbers that are not signed.
///
/// ⇒ ⇒ The protobuf's `uint64` is a string in the JSON encoding too ⇒ ⇒ —
/// so the histogram's count and its buckets arrive as text ⇒ ⇒ ⇒.
fn uint64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) => text.parse::<u64>().ok(),
        Some(serde_json::Value::Number(number)) => number.as_u64(),
        _ => None,
    })
}

/// **A list of them** — the histogram's buckets.
fn uint64s<'de, D>(deserializer: D) -> Result<Vec<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                serde_json::Value::String(text) => text.parse::<u64>().ok(),
                serde_json::Value::Number(number) => number.as_u64(),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    })
}

/// **A list of signed numbers** ⇒ ⇒ — the samples' values ⇒ ⇒ ⇒ — and the
/// JSON encoding writes them as text ⇒ ⇒ (the protobuf's own habit) ⇒ ⇒ ⇒.
fn int64s<'de, D>(deserializer: D) -> Result<Vec<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                serde_json::Value::String(text) => text.parse::<i64>().ok(),
                serde_json::Value::Number(number) => number.as_i64(),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    })
}

/// **An enumeration** ⇒ ⇒ — the number the standard gives it ⇒ ⇒ ⇒ — and
/// the JSON encoding may write the name instead ⇒ ⇒ (the protobuf's JSON
/// habit) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn enum_number<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Number(number)) => number.as_i64().map(|number| number as i32),
        Some(serde_json::Value::String(text)) => match text.as_str() {
            "AGGREGATION_TEMPORALITY_UNSPECIFIED" => Some(0),
            "AGGREGATION_TEMPORALITY_DELTA" => Some(1),
            "AGGREGATION_TEMPORALITY_CUMULATIVE" => Some(2),
            _ => text.parse::<i32>().ok(),
        },
        _ => None,
    })
}

/// A histogram.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Histogram {
    #[serde(default)]
    pub data_points: Vec<HistogramPoint>,
    pub aggregation_temporality: Option<i32>,
}

/// One point of a histogram.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HistogramPoint {
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub time_unix_nano: Option<String>,
    pub start_time_unix_nano: Option<String>,
    /// **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
    #[serde(default)]
    pub exemplars: Vec<Exemplar>,
    /// **The point's flags** ⇒ ⇒ — the first bit says the value was not
    /// recorded ⇒ ⇒ ⇒.
    pub flags: Option<u32>,
    #[serde(default, deserialize_with = "uint64")]
    pub count: Option<u64>,
    pub sum: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    #[serde(default, deserialize_with = "uint64s")]
    pub bucket_counts: Vec<u64>,
    #[serde(default)]
    pub explicit_bounds: Vec<f64>,
}


/// An exponential histogram.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExponentialHistogram {
    #[serde(default)]
    pub data_points: Vec<ExponentialHistogramPoint>,
    pub aggregation_temporality: Option<i32>,
}

/// One point of an exponential histogram.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExponentialHistogramPoint {
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub time_unix_nano: Option<String>,
    pub start_time_unix_nano: Option<String>,
    /// **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
    #[serde(default)]
    pub exemplars: Vec<Exemplar>,
    /// **The point's flags** ⇒ ⇒ — the first bit says the value was not
    /// recorded ⇒ ⇒ ⇒.
    pub flags: Option<u32>,
    #[serde(default, deserialize_with = "uint64")]
    pub count: Option<u64>,
    pub sum: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub scale: Option<i32>,
    #[serde(default, deserialize_with = "uint64")]
    pub zero_count: Option<u64>,
    #[serde(default)]
    pub positive: Option<Buckets>,
    #[serde(default)]
    pub negative: Option<Buckets>,
}

/// The buckets of an exponential histogram.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Buckets {
    pub offset: Option<i32>,
    /// **The counts are whole numbers** ⇒ ⇒ — and the JSON encoding writes
    /// them as text ⇒ ⇒ (the protobuf's own habit) ⇒ ⇒ ⇒ — so both are
    /// read ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "uint64s")]
    pub bucket_counts: Vec<u64>,
}

/// A summary.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    #[serde(default)]
    pub data_points: Vec<SummaryPoint>,
}

/// One point of a summary.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SummaryPoint {
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub time_unix_nano: Option<String>,
    pub start_time_unix_nano: Option<String>,
    /// **The point's flags** ⇒ ⇒ — the first bit says the value was not
    /// recorded ⇒ ⇒ ⇒.
    pub flags: Option<u32>,
    #[serde(default, deserialize_with = "uint64")]
    pub count: Option<u64>,
    pub sum: Option<f64>,
    #[serde(default)]
    pub quantile_values: Vec<QuantileValue>,
}

/// **An exemplar** ⇒ ⇒ — the trace a metric point stands for ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **It is the one link between a metric and a trace** ⇒ ⇒ ⇒ — the point
/// says "this number came from that request" ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Exemplar {
    #[serde(default)]
    pub filtered_attributes: Vec<KeyValue>,
    pub time_unix_nano: Option<String>,
    pub as_double: Option<f64>,
    pub as_int: Option<i64>,
    pub span_id: Option<String>,
    pub trace_id: Option<String>,
}

/// One quantile of a summary.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuantileValue {
    pub quantile: Option<f64>,
    pub value: Option<f64>,
}

// --------------------------------------------------------------------------------------
// The traces — the third signal
// --------------------------------------------------------------------------------------

/// **The OTLP traces request** — the JSON encoding of the protobuf.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportTracesRequest {
    #[serde(default)]
    pub resource_spans: Vec<ResourceSpans>,
}

/// The spans of one resource.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSpans {
    #[serde(default)]
    pub resource: Option<Resource>,
    #[serde(default)]
    pub scope_spans: Vec<ScopeSpans>,
    /// **The schema of the resource's attributes** ⇒ ⇒ — the standard keeps
    /// it here, on the group ⇒ ⇒ ⇒.
    pub schema_url: Option<String>,
}

/// The spans of one scope.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSpans {
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub spans: Vec<Span>,
}

/// **One span** — OTel's own trace data model.
///
/// ⇒ ⇒ **The ids are hex on the wire** ⇒ ⇒ — the JSON encoding of a span's
/// `traceId` and `spanId` is hex, not base64 ⇒ ⇒ ⇒ — and they are kept as
/// the hex they came in as ⇒ ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
    pub parent_span_id: Option<String>,
    /// **The operation** — `POST /checkout` and the like.
    pub name: Option<String>,
    /// **The kind** — OTel's own numbers: `0` unspecified · `1` internal ·
    /// `2` server · `3` client · `4` producer · `5` consumer.
    pub kind: Option<i32>,
    pub start_time_unix_nano: Option<String>,
    pub end_time_unix_nano: Option<String>,
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    #[serde(default)]
    pub events: Vec<SpanEvent>,
    #[serde(default)]
    pub links: Vec<SpanLink>,
    #[serde(default)]
    pub status: Option<Status>,
    pub flags: Option<u32>,
    pub dropped_attributes_count: Option<u32>,
    pub dropped_events_count: Option<u32>,
    pub dropped_links_count: Option<u32>,
    pub trace_state: Option<String>,
}

/// **An event of a span** — something that happened inside it.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpanEvent {
    pub time_unix_nano: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub dropped_attributes_count: Option<u32>,
}

/// **A link of a span** — another span it points at.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpanLink {
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
    pub trace_state: Option<String>,
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    pub dropped_attributes_count: Option<u32>,
    pub flags: Option<u32>,
}

/// **The status of a span** — OTel's own: `0` unset · `1` ok · `2` error.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub code: Option<i32>,
    pub message: Option<String>,
}

/// **The kinds of a span** — OTel's own numbers, and their names.
pub const SPAN_KINDS: [&str; 6] = [
    "unspecified",
    "internal",
    "server",
    "client",
    "producer",
    "consumer",
];

/// **The name of a span's kind** — OTel's own.
pub fn span_kind_of(kind: Option<i32>) -> &'static str {
    match kind {
        Some(number) if (1..=5).contains(&number) => SPAN_KINDS[number as usize],
        _ => "unspecified",
    }
}

// --------------------------------------------------------------------------------------
// The profiles — the fourth signal
// --------------------------------------------------------------------------------------

/// **The OTLP profiles request** — the JSON encoding of the protobuf.
///
/// ⇒ ⇒ **The path is the standard's own** ⇒ ⇒ — `/v1development/profiles`
/// ⇒ ⇒ — and the signal is **Alpha** ⇒ ⇒ (the standard says so) ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportProfilesRequest {
    #[serde(default)]
    pub resource_profiles: Vec<ResourceProfiles>,
}

/// The profiles of one resource.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResourceProfiles {
    pub resource: Option<Resource>,
    #[serde(default)]
    pub scope_profiles: Vec<ScopeProfiles>,
    /// **The schema of the resource's attributes** ⇒ ⇒ — the standard keeps
    /// it here, on the group ⇒ ⇒ ⇒.
    pub schema_url: Option<String>,
}

/// The profiles of one scope.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeProfiles {
    pub scope: Option<Scope>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    /// **The schema of the scope's attributes** ⇒ ⇒ ⇒.
    pub schema_url: Option<String>,
}

/// **One profile** — OTel's own profile data model.
///
/// ⇒ ⇒ **The field numbers are the standard's** ⇒ ⇒ — the ones in
/// `opentelemetry/proto/profiles/v1development/profiles.proto` ⇒ ⇒ ⇒ — and
/// the protobuf decoder reads the same fields (see [`crate::service::otel_proto`])
/// ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **A profile is a dictionary with a few samples in it** ⇒ ⇒ — the
/// samples point at the profile's own tables by index ⇒ ⇒ ⇒ — and the
/// tables are kept beside them ⇒ ⇒ (see [`OtelProfile::profile_tables`])
/// ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// **The kinds of the samples** ⇒ ⇒ — `cpu`/`nanoseconds` and the like
    /// ⇒ ⇒ ⇒ — and they are the indices into the string table ⇒ ⇒ ⇒.
    #[serde(default)]
    pub sample_type: Vec<ValueType>,
    /// **The samples** ⇒ ⇒ — the stack traces with their values ⇒ ⇒ ⇒.
    #[serde(default)]
    pub sample: Vec<Sample>,
    /// **The binaries the profile saw** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub mapping_table: Vec<Mapping>,
    /// **The places the program was** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub location_table: Vec<Location>,
    /// **The places the samples point at** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub location_indices: Vec<i32>,
    /// **The functions the places were in** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub function_table: Vec<Function>,
    /// **The attributes the samples point at** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub attribute_table: Vec<KeyValue>,
    /// **The units of the attributes** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub attribute_units: Vec<AttributeUnit>,
    /// **The traces the samples point at** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub link_table: Vec<Link>,
    /// **The strings everything points at** ⇒ ⇒ ⇒ — the table is the
    /// dictionary of the profile ⇒ ⇒ ⇒.
    #[serde(default)]
    pub string_table: Vec<String>,
    /// **When the profile was taken** ⇒ ⇒ — nanoseconds past the epoch ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64")]
    pub time_nanos: Option<i64>,
    /// **How long the profile covers** ⇒ ⇒ — nanoseconds ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64")]
    pub duration_nanos: Option<i64>,
    /// **The kind of the events between the samples** ⇒ ⇒ ⇒.
    pub period_type: Option<ValueType>,
    /// **How many events there are between the samples** ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64")]
    pub period: Option<i64>,
    /// **The comments** ⇒ ⇒ — free text for the reader ⇒ ⇒ ⇒ — and they are
    /// the indices into the string table ⇒ ⇒ ⇒.
    #[serde(default)]
    pub comment_strindices: Vec<i32>,
    /// **The sample type the reader wants by default** ⇒ ⇒ ⇒.
    pub default_sample_type_strindex: Option<i32>,
    /// **The profile's own id** ⇒ ⇒ — sixteen bytes ⇒ ⇒ ⇒.
    pub profile_id: Option<String>,
    /// **The profile's own attributes** ⇒ ⇒ ⇒.
    #[serde(default)]
    pub attributes: Vec<KeyValue>,
    /// **What the exporter dropped** ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<u32>,
    /// **The format of the payload the producer sent** ⇒ ⇒ — `pprof`, `jfr`
    /// and the like ⇒ ⇒ ⇒.
    pub original_payload_format: Option<String>,
    /// **The payload the producer sent** ⇒ ⇒ — the bytes as they came ⇒ ⇒ ⇒.
    pub original_payload: Option<String>,
}

/// **A kind of value** ⇒ ⇒ — a name and a unit ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The names are indices into the string table** ⇒ ⇒ — the profile's
/// own dictionary ⇒ ⇒ ⇒ — and they are made whole when the profile is kept
/// ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ValueType {
    pub type_strindex: Option<i32>,
    pub unit_strindex: Option<i32>,
    /// **The temporality** ⇒ ⇒ — OTel's own numbers ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "enum_number")]
    pub aggregation_temporality: Option<i32>,
}

/// **One sample** ⇒ ⇒ — the values of one stack trace ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub locations_start_index: Option<i32>,
    pub locations_length: Option<i32>,
    /// **The values** ⇒ ⇒ — the count and the duration of the sample ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "int64s")]
    pub value: Vec<i64>,
    /// **The attributes of the sample** ⇒ ⇒ — the indices into the profile's
    /// attribute table ⇒ ⇒ ⇒.
    #[serde(default)]
    pub attribute_indices: Vec<i32>,
    /// **The trace the sample belongs to** ⇒ ⇒ — the index into the link
    /// table ⇒ ⇒ ⇒.
    pub link_index: Option<i32>,
    /// **The moments of the sample** ⇒ ⇒ — nanoseconds ⇒ ⇒ ⇒.
    #[serde(default, deserialize_with = "uint64s")]
    pub timestamps_unix_nano: Vec<u64>,
}

/// **A binary of the profile** ⇒ ⇒ — the memory it took ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mapping {
    #[serde(default, deserialize_with = "uint64")]
    pub memory_start: Option<u64>,
    #[serde(default, deserialize_with = "uint64")]
    pub memory_limit: Option<u64>,
    #[serde(default, deserialize_with = "uint64")]
    pub file_offset: Option<u64>,
    pub filename_strindex: Option<i32>,
    #[serde(default)]
    pub attribute_indices: Vec<i32>,
    pub has_functions: Option<bool>,
    pub has_filenames: Option<bool>,
    pub has_line_numbers: Option<bool>,
    pub has_inline_frames: Option<bool>,
}

/// **A place the program was** ⇒ ⇒ — an address and its lines ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub mapping_index: Option<i32>,
    #[serde(default, deserialize_with = "uint64")]
    pub address: Option<u64>,
    #[serde(default)]
    pub line: Vec<Line>,
    pub is_folded: Option<bool>,
    #[serde(default)]
    pub attribute_indices: Vec<i32>,
}

/// **One line of a place** ⇒ ⇒ — the function and where in it ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub function_index: Option<i32>,
    #[serde(default, deserialize_with = "int64")]
    pub line: Option<i64>,
    #[serde(default, deserialize_with = "int64")]
    pub column: Option<i64>,
}

/// **A function of the program** ⇒ ⇒ — its name and its file ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Function {
    pub name_strindex: Option<i32>,
    pub system_name_strindex: Option<i32>,
    pub filename_strindex: Option<i32>,
    #[serde(default, deserialize_with = "int64")]
    pub start_line: Option<i64>,
}

/// **The unit of an attribute** ⇒ ⇒ — the attribute and the unit ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttributeUnit {
    pub attribute_key_strindex: Option<i32>,
    pub unit_strindex: Option<i32>,
}

/// **A trace a sample points at** ⇒ ⇒ — the trace and the span ⇒ ⇒ ⇒.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
}

// --------------------------------------------------------------------------------------
// What we keep
// --------------------------------------------------------------------------------------

/// **The attributes, in the three maps.**
///
/// **The rules** — a string goes in the text map, a number in the number map,
/// and everything else (a flag, an array, a map of values, a byte string) goes
/// in the text map as the text it has ⇒ ⇒ — so a query reads one map for the
/// names it knows are text and one for the names it knows are numbers ⇒ ⇒ ⇒.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Attributes {
    #[serde(rename = "attrs_string")]
    pub string: BTreeMap<String, String>,
    #[serde(rename = "attrs_number")]
    pub number: BTreeMap<String, f64>,
    /// The values that are dates — none of OTel's own kinds is a date, but the
    /// map is here so the shape does not change when one arrives.
    #[serde(rename = "attrs_date")]
    pub date: BTreeMap<String, String>,
}

impl Attributes {
    /// **Take an attribute list apart** — into the three maps.
    pub fn of(list: &[KeyValue]) -> Self {
        let mut out = Attributes::default();
        for item in list {
            let Some(value) = &item.value else {
                continue;
            };
            if let Some(text) = &value.string_value {
                out.string.insert(item.key.clone(), text.clone());
            } else if let Some(number) = value.double_value {
                out.number.insert(item.key.clone(), number);
            } else if let Some(number) = value.int_value {
                out.number.insert(item.key.clone(), number as f64);
            } else if let Some(flag) = value.bool_value {
                out.string.insert(item.key.clone(), flag.to_string());
            } else if let Some(bytes) = &value.bytes_value {
                out.string.insert(item.key.clone(), bytes.clone());
            } else if let Some(array) = &value.array_value {
                let parts: Vec<String> = array
                    .values
                    .iter()
                    .map(|value| {
                        value
                            .string_value
                            .clone()
                            .unwrap_or_else(|| format!("{value:?}"))
                    })
                    .collect();
                out.string.insert(item.key.clone(), parts.join(", "));
            } else if let Some(list) = &value.kvlist_value {
                let parts: Vec<String> = list
                    .values
                    .iter()
                    .map(|item| {
                        format!(
                            "{}={}",
                            item.key,
                            item.value
                                .as_ref()
                                .and_then(|value| value.string_value.clone())
                                .unwrap_or_default()
                        )
                    })
                    .collect();
                out.string.insert(item.key.clone(), parts.join(", "));
            }
        }
        out
    }

    /// **The attributes as one JSON document** — for the engines that have no
    /// maps ⇒ ⇒ (they keep the map's contents in a text column ⇒ ⇒) ⇒ ⇒ ⇒.
    pub fn as_json(&self) -> String {
        let mut object = serde_json::Map::new();
        for (key, value) in &self.string {
            object.insert(key.clone(), serde_json::Value::String(value.clone()));
        }
        for (key, value) in &self.number {
            object.insert(
                key.clone(),
                serde_json::Number::from_f64(*value)
                    .map(serde_json::Value::Number)
                    .unwrap_or(serde_json::Value::Null),
            );
        }
        serde_json::Value::Object(object).to_string()
    }

    /// **The attributes out of a JSON document** — the other way round.
    pub fn from_json(text: &str) -> Self {
        let mut out = Attributes::default();
        let Ok(serde_json::Value::Object(object)) = serde_json::from_str(text) else {
            return out;
        };
        for (key, value) in object {
            match value {
                serde_json::Value::String(text) => {
                    out.string.insert(key, text);
                }
                serde_json::Value::Number(number) => {
                    if let Some(value) = number.as_f64() {
                        out.number.insert(key, value);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// **The value of one attribute** — as text, whatever kind it was.
    pub fn text_of(&self, key: &str) -> Option<String> {
        if let Some(value) = self.string.get(key) {
            return Some(value.clone());
        }
        self.number.get(key).map(|value| value.to_string())
    }
}

/// **A map as a JSON object** — for the engines that keep a map in a text
/// column ⇒ ⇒ ⇒.
pub fn map_json(entries: &BTreeMap<String, String>) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (key, value) in entries {
        object.insert(key.clone(), serde_json::Value::String(value.clone()));
    }
    serde_json::Value::Object(object)
}

/// **A map of numbers as a JSON object** — the same, with the numbers.
pub fn number_json(entries: &BTreeMap<String, f64>) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (key, value) in entries {
        object.insert(
            key.clone(),
            serde_json::Number::from_f64(*value)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
        );
    }
    serde_json::Value::Object(object)
}

/// **A map out of a JSON object** — the text map.
///
/// ⇒ ⇒ **The engines that keep a map in a text column give it as text** ⇒ ⇒
/// — SQLite has no map type ⇒ ⇒ ⇒ — so the JSON comes back as a string and
/// has to be read out of it ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn text_of(value: &serde_json::Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(object) = value {
        for (key, value) in object {
            if let serde_json::Value::String(text) = value {
                out.insert(key.clone(), text.clone());
            }
        }
    }
    out
}

/// **The JSON inside a text** ⇒ ⇒ — the engines with no map type keep one as
/// text ⇒ ⇒ ⇒ — and the text is JSON ⇒ ⇒ ⇒.
fn json_in_text(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::String(text) => {
            serde_json::from_str(text).unwrap_or(serde_json::Value::Null)
        }
        other => other.clone(),
    }
}

/// **A map of numbers out of a JSON object** — the number map.
fn numbers_of(value: &serde_json::Value) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(object) = value {
        for (key, value) in object {
            if let Some(number) = value.as_f64() {
                out.insert(key.clone(), number);
            }
        }
    }
    out
}

/// **A log record out of a JSON row** — for the engines that answer in JSON.
pub fn log_from_value(row: &serde_json::Value) -> Result<OtelLog> {
    Ok(OtelLog {
        resource_id: text(row, "resource_id"),
        scope_name: optional_text(row, "scope_name"),
        scope_version: optional_text(row, "scope_version"),
        timestamp: row.get("timestamp").and_then(|value| value.as_i64()).unwrap_or(0),
        observed_timestamp: row.get("observed_timestamp").and_then(|value| value.as_i64()),
        severity_number: row.get("severity_number").and_then(|value| value.as_i64()),
        severity_text: optional_text(row, "severity_text"),
        body: optional_text(row, "body"),
        trace_id: optional_text(row, "trace_id"),
        span_id: optional_text(row, "span_id"),
        flags: row.get("flags").and_then(|value| value.as_i64()),
        event_name: optional_text(row, "event_name"),
        dropped_attributes_count: row.get("dropped_attributes_count").and_then(|value| value.as_i64()),
        attributes: Attributes {
            string: text_of(&json_in_text(
                row.get("attrs_string").unwrap_or(&serde_json::Value::Null),
            )),
            number: numbers_of(&json_in_text(
                row.get("attrs_number").unwrap_or(&serde_json::Value::Null),
            )),
            date: BTreeMap::new(),
        },
        state: optional_text(row, "state"),
        state_from: optional_text(row, "state_from"),
        state_to: optional_text(row, "state_to"),
        comment: optional_text(row, "comment"),
    })
}

/// **A span out of a JSON row**.
pub fn span_from_value(row: &serde_json::Value) -> Result<OtelSpan> {
    Ok(OtelSpan {
        resource_id: text(row, "resource_id"),
        scope_name: optional_text(row, "scope_name"),
        scope_version: optional_text(row, "scope_version"),
        trace_id: text(row, "trace_id"),
        span_id: text(row, "span_id"),
        parent_span_id: optional_text(row, "parent_span_id"),
        name: text(row, "name"),
        kind: text(row, "kind"),
        start_timestamp: row
            .get("start_timestamp")
            .and_then(|value| value.as_i64())
            .unwrap_or(0),
        end_timestamp: row.get("end_timestamp").and_then(|value| value.as_i64()),
        status_code: row.get("status_code").and_then(|value| value.as_i64()),
        status_message: optional_text(row, "status_message"),
        flags: row.get("flags").and_then(|value| value.as_i64()),
        dropped_attributes_count: row
            .get("dropped_attributes_count")
            .and_then(|value| value.as_i64()),
        dropped_events_count: row.get("dropped_events_count").and_then(|value| value.as_i64()),
        dropped_links_count: row.get("dropped_links_count").and_then(|value| value.as_i64()),
        trace_state: optional_text(row, "trace_state"),
        events: optional_text(row, "events"),
        links: optional_text(row, "links"),
        attributes: Attributes {
            string: text_of(&json_in_text(
                row.get("attrs_string").unwrap_or(&serde_json::Value::Null),
            )),
            number: numbers_of(&json_in_text(
                row.get("attrs_number").unwrap_or(&serde_json::Value::Null),
            )),
            date: BTreeMap::new(),
        },
    })
}

/// **A profile out of a JSON row**.
pub fn profile_from_value(row: &serde_json::Value) -> Result<OtelProfile> {
    Ok(OtelProfile {
        resource_id: text(row, "resource_id"),
        scope_name: optional_text(row, "scope_name"),
        scope_version: optional_text(row, "scope_version"),
        profile_id: text(row, "profile_id"),
        start_timestamp: row
            .get("start_timestamp")
            .and_then(|value| value.as_i64())
            .unwrap_or(0),
        duration_nanos: row.get("duration_nanos").and_then(|value| value.as_i64()),
        period_type: optional_text(row, "period_type"),
        period: row.get("period").and_then(|value| value.as_i64()),
        comment: optional_text(row, "comment"),
        sample_type: optional_text(row, "sample_type"),
        sample: optional_text(row, "sample"),
        profile_tables: optional_text(row, "profile_tables"),
        original_payload_format: optional_text(row, "original_payload_format"),
        original_payload: optional_text(row, "original_payload"),
        dropped_attributes_count: row
            .get("dropped_attributes_count")
            .and_then(|value| value.as_i64()),
        attributes: Attributes {
            string: text_of(&json_in_text(
                row.get("attrs_string").unwrap_or(&serde_json::Value::Null),
            )),
            number: numbers_of(&json_in_text(
                row.get("attrs_number").unwrap_or(&serde_json::Value::Null),
            )),
            date: BTreeMap::new(),
        },
    })
}

/// **A metric point out of a JSON row**.
pub fn metric_from_value(row: &serde_json::Value) -> Result<OtelMetric> {    Ok(OtelMetric {
        resource_id: text(row, "resource_id"),
        scope_name: optional_text(row, "scope_name"),
        scope_version: optional_text(row, "scope_version"),
        name: text(row, "name"),
        kind: text(row, "kind"),
        timestamp: row.get("timestamp").and_then(|value| value.as_i64()).unwrap_or(0),
        value: row.get("value").and_then(|value| value.as_f64()),
        unit: optional_text(row, "unit"),
        is_monotonic: row.get("is_monotonic").and_then(|value| value.as_bool()),
        count: row.get("count").and_then(|value| value.as_i64()),
        sum: row.get("sum").and_then(|value| value.as_f64()),
        min: row.get("min").and_then(|value| value.as_f64()),
        max: row.get("max").and_then(|value| value.as_f64()),
        buckets: numbers_of(&json_in_text(
            row.get("bucket_counts").unwrap_or(&serde_json::Value::Null),
        )),
        description: optional_text(row, "description"),
        aggregation_temporality: optional_text(row, "aggregation_temporality"),
        start_timestamp: row.get("start_timestamp").and_then(|value| value.as_i64()),
        scale: row.get("scale").and_then(|value| value.as_i64()),
        zero_count: row.get("zero_count").and_then(|value| value.as_i64()),
        negative_buckets: numbers_of(&json_in_text(
            row.get("negative_buckets").unwrap_or(&serde_json::Value::Null),
        )),
        quantiles: numbers_of(&json_in_text(
            row.get("quantiles").unwrap_or(&serde_json::Value::Null),
        )),
        flags: row.get("flags").and_then(|value| value.as_i64()),
        exemplars: optional_text(row, "exemplars"),
        attributes: Attributes {
            string: text_of(&json_in_text(
                row.get("attrs_string").unwrap_or(&serde_json::Value::Null),
            )),
            number: numbers_of(&json_in_text(
                row.get("attrs_number").unwrap_or(&serde_json::Value::Null),
            )),
            date: BTreeMap::new(),
        },
    })
}

/// **A resource out of a JSON row**.
pub fn resource_from_value(row: &serde_json::Value) -> Result<OtelResource> {
    Ok(OtelResource {
        resource_id: text(row, "resource_id"),
        kind: text(row, "kind"),
        schema_url: optional_text(row, "schema_url"),
        dropped_attributes_count: row.get("dropped_attributes_count").and_then(|value| value.as_i64()),
        attributes: Attributes {
            string: text_of(&json_in_text(
                row.get("attrs_string").unwrap_or(&serde_json::Value::Null),
            )),
            number: numbers_of(&json_in_text(
                row.get("attrs_number").unwrap_or(&serde_json::Value::Null),
            )),
            date: BTreeMap::new(),
        },
        known: BTreeMap::new(),
    })
}

/// **The text of a column** — the empty string when it is not there.
fn text(row: &serde_json::Value, name: &str) -> String {
    optional_text(row, name).unwrap_or_default()
}

/// **The text of a column that may be null**.
fn optional_text(row: &serde_json::Value, name: &str) -> Option<String> {
    row.get(name).and_then(|value| value.as_str()).map(|value| value.to_string())
}

/// **A resource, as we keep it.**
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct OtelResource {
    /// The identity of the resource — the hash of its attributes.
    pub resource_id: String,
    /// **What the exporter dropped** ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<i64>,
    /// The kind — `host` · `container` · `cloud` · `process` · `service` ·
    /// `agent` · `other`.
    pub kind: String,
    pub schema_url: Option<String>,
    pub attributes: Attributes,
    /// **The well-known attributes** — the column and its value.
    ///
    /// **They are typed into columns of their own** ⇒ ⇒ — so a query filters
    /// on `host_name` and not on a map ⇒ ⇒ ⇒.
    pub known: BTreeMap<String, String>,
}

/// **A moment in nanoseconds, over the wire, as text.**
///
/// ⇒ ⇒ **The nanoseconds do not fit in a JSON number** ⇒ ⇒ — 1.8 × 10¹⁸ is
/// past 2⁵³ ⇒ ⇒ ⇒ — and a browser's number keeps fifteen digits, so the
/// last ones are lost ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The moment goes over the
/// wire as text** ⇒ ⇒ ⇒ ⇒ ⇒ — which is what OTLP does with its own 64-bit
/// integers ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn nanos_as_text<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&value.to_string())
}

/// **A moment in nanoseconds that may be missing** — over the wire, as text.
fn optional_nanos_as_text<S>(value: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(value) => serializer.serialize_str(&value.to_string()),
        None => serializer.serialize_none(),
    }
}

/// **A log record, as we keep it.**
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct OtelLog {
    pub resource_id: String,
    pub scope_name: Option<String>,
    pub scope_version: Option<String>,
    /// **The moment — nanoseconds.**
    #[serde(serialize_with = "nanos_as_text")]
    pub timestamp: i64,
    #[serde(serialize_with = "optional_nanos_as_text")]
    pub observed_timestamp: Option<i64>,
    pub severity_number: Option<i64>,
    pub severity_text: Option<String>,
    pub body: Option<String>,
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
    pub flags: Option<i64>,
    /// **The event's name** ⇒ ⇒ — what the record is about ⇒ ⇒ ⇒.
    pub event_name: Option<String>,
    /// **What the exporter dropped** ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<i64>,
    pub attributes: Attributes,
    /// **The bones** — the state the record is about, and the two it came
    /// from and went to.
    pub state: Option<String>,
    pub state_from: Option<String>,
    pub state_to: Option<String>,
    /// **The skin** — what a person says about it.
    pub comment: Option<String>,
}


/// **A point's attributes** ⇒ ⇒ — the scope's own come first ⇒ ⇒ — and the
/// point's own win ⇒ ⇒ ⇒ — the same rule the records and the spans follow ⇒
/// ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn point_attributes(scope: Option<&Scope>, own: &[KeyValue]) -> Attributes {
    let mut attributes = Attributes::of(
        &scope
            .map(|scope| scope.attributes.clone())
            .unwrap_or_default(),
    );
    let own = Attributes::of(own);
    attributes.string.extend(own.string);
    attributes.number.extend(own.number);
    attributes.date.extend(own.date);
    attributes
}

/// **A metric point, as we keep it.**
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct OtelMetric {
    pub resource_id: String,
    pub scope_name: Option<String>,
    pub scope_version: Option<String>,
    pub name: String,
    /// The kind — `gauge` · `sum` · `histogram` · `exponential_histogram` ·
    /// `summary`.
    pub kind: String,
    /// **The moment — nanoseconds.**
    #[serde(serialize_with = "nanos_as_text")]
    pub timestamp: i64,
    pub value: Option<f64>,
    pub unit: Option<String>,
    pub is_monotonic: Option<bool>,
    pub count: Option<i64>,
    pub sum: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The histogram's buckets — the bound and how many values fell in it.
    pub buckets: BTreeMap<String, f64>,
    /// **The metric's own description** ⇒ ⇒ — what the number is for ⇒ ⇒ ⇒.
    pub description: Option<String>,
    /// **The temporality** ⇒ ⇒ — `delta` or `cumulative` ⇒ ⇒ ⇒.
    pub aggregation_temporality: Option<String>,
    /// **The window the point counts** ⇒ ⇒ — when it began ⇒ ⇒ ⇒.
    #[serde(serialize_with = "optional_nanos_as_text")]
    pub start_timestamp: Option<i64>,
    /// **The exponential histogram's scale** ⇒ ⇒ ⇒.
    pub scale: Option<i64>,
    /// **The zeroes** ⇒ ⇒ ⇒.
    pub zero_count: Option<i64>,
    /// **The negative buckets** ⇒ ⇒ ⇒.
    pub negative_buckets: BTreeMap<String, f64>,
    /// **The summary's quantiles** ⇒ ⇒ ⇒.
    pub quantiles: BTreeMap<String, f64>,
    /// **The point's flags** ⇒ ⇒ ⇒.
    pub flags: Option<i64>,
    /// **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒ — as
    /// they came, as JSON ⇒ ⇒ ⇒.
    pub exemplars: Option<String>,
    pub attributes: Attributes,
}

/// **A span, as we keep it.**
///
/// **The moments are nanoseconds** ⇒ ⇒ — and they go over the wire as text,
/// like the log record's ⇒ ⇒ ⇒.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct OtelSpan {
    pub resource_id: String,
    pub scope_name: Option<String>,
    pub scope_version: Option<String>,
    /// **The trace it belongs to** — the hex of sixteen bytes.
    pub trace_id: String,
    /// **The span's own id** — the hex of eight bytes.
    pub span_id: String,
    /// **The span it came from** — and empty at the top of a trace.
    pub parent_span_id: Option<String>,
    /// **The operation** — `POST /checkout` and the like.
    pub name: String,
    /// **The kind** — `internal` · `server` · `client` · `producer` ·
    /// `consumer`.
    pub kind: String,
    /// **When it began** — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub start_timestamp: i64,
    /// **When it ended** — and it may not have ended yet.
    #[serde(serialize_with = "optional_nanos_as_text")]
    pub end_timestamp: Option<i64>,
    /// **The status** — `0` unset · `1` ok · `2` error.
    pub status_code: Option<i64>,
    pub status_message: Option<String>,
    pub flags: Option<i64>,
    pub dropped_attributes_count: Option<i64>,
    pub dropped_events_count: Option<i64>,
    pub dropped_links_count: Option<i64>,
    pub trace_state: Option<String>,
    /// **The events of the span** — as they came, as JSON.
    pub events: Option<String>,
    /// **The links of the span** — as they came, as JSON.
    pub links: Option<String>,
    pub attributes: Attributes,
}

/// **A profile, as we keep it.**
///
/// ⇒ ⇒ **The samples are one column of JSON** ⇒ ⇒ — they are facts of the
/// profile and not rows of their own ⇒ ⇒ (the same rule the span's events
/// and links follow) ⇒ ⇒ ⇒ — and a table of samples would have to carry the
/// profile's dictionary beside it anyway ⇒ ⇒ (the samples point into it by
/// index) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct OtelProfile {
    pub resource_id: String,
    pub scope_name: Option<String>,
    pub scope_version: Option<String>,
    /// **The profile's own id** — the hex of OTel's sixteen bytes.
    pub profile_id: String,
    /// **When the profile was taken** — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub start_timestamp: i64,
    /// **How long the profile covers** — nanoseconds.
    pub duration_nanos: Option<i64>,
    /// **The kind of the events between the samples** ⇒ ⇒ — the type and the
    /// unit it points at, made whole ⇒ ⇒ ⇒.
    pub period_type: Option<String>,
    /// **How many events there are between the samples** ⇒ ⇒ ⇒.
    pub period: Option<i64>,
    /// **The comments of the profile** — as they came, as JSON.
    pub comment: Option<String>,
    /// **The kinds of the samples** — as they came, as JSON.
    pub sample_type: Option<String>,
    /// **The samples of the profile** — as they came, as JSON.
    pub sample: Option<String>,
    /// **The tables of the profile** ⇒ ⇒ — the dictionary the samples point
    /// into ⇒ ⇒ ⇒ — and without them the samples say nothing ⇒ ⇒ ⇒ ⇒ ⇒
    /// **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub profile_tables: Option<String>,
    /// **The format of the payload the producer sent** ⇒ ⇒ ⇒.
    pub original_payload_format: Option<String>,
    /// **The payload the producer sent** — the bytes as they came.
    pub original_payload: Option<String>,
    /// **What the exporter dropped** ⇒ ⇒ ⇒.
    pub dropped_attributes_count: Option<i64>,
    pub attributes: Attributes,
}

/// **The kinds of resource** — and the well-known attributes of each.
///
/// **The names are the semantic conventions'** ⇒ ⇒ — `host.name`,
/// `service.name`, and the like ⇒ ⇒ — and the column is the snake_case of
/// the name ⇒ ⇒ ⇒.
pub const KINDS: &[(&str, &[&str])] = &[
    (
        "host",
        &[
            "host_id",
            "host_name",
            "host_type",
            "host_arch",
            "host_os_name",
            "host_os_type",
            "host_os_version",
            "host_image_id",
            "host_image_name",
            "host_image_version",
        ],
    ),
    (
        "container",
        &[
            "container_id",
            "container_name",
            "container_image_name",
            "container_image_id",
            "container_image_tags",
            "container_runtime",
        ],
    ),
    (
        "cloud",
        &[
            "cloud_provider",
            "cloud_account_id",
            "cloud_region",
            "cloud_availability_zone",
            "cloud_platform",
        ],
    ),
    (
        "process",
        &[
            "process_pid",
            "process_executable_name",
            "process_executable_path",
            "process_command_line",
            "process_command_args",
            "process_owner",
            "process_runtime_name",
            "process_runtime_version",
        ],
    ),
    (
        "service",
        &[
            "service_name",
            "service_namespace",
            "service_instance_id",
            "service_version",
        ],
    ),
];

/// **The column of a well-known attribute** — the snake_case of its name.
///
/// `host.name` ⇒ `host_name` ⇒ ⇒ — and the name that is not in the table of
/// any kind is an attribute of no kind ⇒ ⇒ (it stays in the maps) ⇒ ⇒ ⇒.
pub fn column_of(attribute: &str) -> Option<&'static str> {
    for (kind, columns) in KINDS {
        let prefix = match *kind {
            "host" => "host.",
            "container" => "container.",
            "cloud" => "cloud.",
            "process" => "process.",
            "service" => "service.",
            _ => continue,
        };
        if let Some(rest) = attribute.strip_prefix(prefix) {
            let column = format!("{kind}_{}", rest.replace('.', "_"));
            // **The column has to be one we have** ⇒ ⇒ — the semantic
            // conventions grow, and a name we do not have is an attribute of
            // no kind ⇒ ⇒ ⇒.
            if columns.contains(&column.as_str()) {
                // The list is static, so the lookup is safe.
                return columns
                    .iter()
                    .find(|name| **name == column)
                    .copied();
            }
        }
    }
    None
}

/// **The kind of a resource** — the one whose attributes it carries.
pub fn kind_of(attributes: &Attributes) -> &'static str {
    for (kind, _) in KINDS {
        let prefix = match *kind {
            "host" => "host.",
            "container" => "container.",
            "cloud" => "cloud.",
            "process" => "process.",
            "service" => "service.",
            _ => continue,
        };
        if attributes
            .string
            .keys()
            .chain(attributes.number.keys())
            .any(|name| name.starts_with(prefix))
        {
            return kind;
        }
    }
    "other"
}

/// **The identity of a resource** — the hash of its attributes.
///
/// **The same attributes are the same resource** ⇒ ⇒ — and the hash is of the
/// attributes in the order they are sorted into ⇒ ⇒ ⇒.
pub fn resource_id(attributes: &Attributes, schema_url: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for (key, value) in &attributes.string {
        hasher.update(key.as_bytes());
        hasher.update([0]);
        hasher.update(value.as_bytes());
        hasher.update([0]);
    }
    for (key, value) in &attributes.number {
        hasher.update(key.as_bytes());
        hasher.update([0]);
        hasher.update(value.to_bits().to_le_bytes());
        hasher.update([0]);
    }
    if let Some(url) = schema_url {
        hasher.update(url.as_bytes());
    }
    let digest = hasher.finalize();
    digest[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// **The nanoseconds of a moment** — the wire's string, as a number.
pub fn nanos(value: &Option<String>) -> Option<i64> {
    value.as_ref().and_then(|text| text.parse::<i64>().ok())
}

/// **The body of a record** — as text, whatever kind it was.
pub fn body_of(body: &Option<AnyValue>) -> Option<String> {
    let body = body.as_ref()?;
    if let Some(text) = &body.string_value {
        return Some(text.clone());
    }
    if let Some(number) = body.double_value {
        return Some(number.to_string());
    }
    if let Some(number) = body.int_value {
        return Some(number.to_string());
    }
    if let Some(flag) = body.bool_value {
        return Some(flag.to_string());
    }
    if let Some(bytes) = &body.bytes_value {
        return Some(bytes.clone());
    }
    // **A body that is not a plain value is kept whole** ⇒ ⇒ — an array or
    // a map of values is the body itself ⇒ ⇒ — and dropping it would lose
    // a fact the producer took the trouble to send ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if let Some(list) = &body.array_value {
        return Some(json_of(list));
    }
    if let Some(list) = &body.kvlist_value {
        return Some(json_of_list(list));
    }
    None
}

/// **A body that is a list of values** ⇒ ⇒ — as the JSON it came in as ⇒ ⇒ ⇒.
fn json_of(list: &ArrayValue) -> String {
    let values: Vec<serde_json::Value> = list
        .values
        .iter()
        .map(|value| {
            serde_json::json!({
                "stringValue": value.string_value,
                "boolValue": value.bool_value,
                "intValue": value.int_value,
                "doubleValue": value.double_value,
                "bytesValue": value.bytes_value,
                "arrayValue": value.array_value.as_ref().map(json_of),
                "kvlistValue": value.kvlist_value.as_ref().map(json_of_list),
            })
        })
        .collect();
    serde_json::Value::Array(values).to_string()
}

/// **A body that is a map of values** ⇒ ⇒ — as the JSON it came in as ⇒ ⇒ ⇒.
fn json_of_list(list: &KeyValueList) -> String {
    let values: Vec<serde_json::Value> = list
        .values
        .iter()
        .map(|item| {
            serde_json::json!({
                "key": item.key,
                "value": item.value.as_ref().map(|value| serde_json::json!({
                    "stringValue": value.string_value,
                    "boolValue": value.bool_value,
                    "intValue": value.int_value,
                    "doubleValue": value.double_value,
                    "bytesValue": value.bytes_value,
                })),
            })
        })
        .collect();
    serde_json::Value::Array(values).to_string()
}

/// **The bytes of an id** — base64 on the wire, hex in our column.
pub fn id_of(value: &Option<String>) -> Option<String> {
    let text = value.as_ref()?;
    if text.is_empty() {
        return None;
    }
    // **The hex is the id's own form** ⇒ ⇒ — OTel's ids are sixteen and eight
    // bytes, and the hex says which bytes they are ⇒ ⇒ ⇒.
    if text.len() % 2 == 0 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(text.to_lowercase());
    }
    // **Otherwise it is base64** ⇒ ⇒ — the protobuf's JSON encoding of bytes
    // ⇒ ⇒ — and the bytes are hexed ⇒ ⇒ ⇒.
    base64_decode(text).map(|bytes| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    })
}

/// **The bytes of a base64 string** — the wire's own encoding.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for character in text.chars() {
        if character == '=' || character == '\n' || character == '\r' {
            continue;
        }
        let index = TABLE.iter().position(|byte| *byte as char == character)? as u32;
        buffer = (buffer << 6) | index;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// **The state machine's bones and its skin** — the attributes that carry them.
///
/// **A log record is a commented state machine snapshot** ⇒ ⇒ — so the
/// record's attributes named `state`, `state_from` and `state_to` are the
/// **bones** and the one named `comment` is the **skin** ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ They are lifted into their own columns ⇒ ⇒ — so a query asks for
/// the state without digging into a map ⇒ ⇒ — and they are not in the maps
/// any more ⇒ ⇒ ⇒.
pub const STATE_ATTRIBUTES: [&str; 4] = ["state", "state_from", "state_to", "comment"];

/// **The rows of one OTLP logs request** — the resources and the records.
pub fn logs_of(request: &ExportLogsRequest) -> Result<(Vec<OtelResource>, Vec<OtelLog>)> {
    let mut resources = Vec::new();
    let mut logs = Vec::new();
    for group in &request.resource_logs {
        let resource = resource_of(group.resource.as_ref(), group.schema_url.as_deref());
        for scope in &group.scope_logs {
            for record in &scope.log_records {
                logs.push(log_of(&resource, scope.scope.as_ref(), record));
            }
        }
        resources.push(resource);
    }
    Ok((resources, logs))
}

/// **The rows of one OTLP metrics request** — the resources and the points.
pub fn metrics_of(
    request: &ExportMetricsRequest,
) -> Result<(Vec<OtelResource>, Vec<OtelMetric>)> {
    let mut resources = Vec::new();
    let mut metrics = Vec::new();
    for group in &request.resource_metrics {
        let resource = resource_of(group.resource.as_ref(), group.schema_url.as_deref());
        for scope in &group.scope_metrics {
            for metric in &scope.metrics {
                metrics.extend(metric_of(&resource, scope.scope.as_ref(), metric));
            }
        }
        resources.push(resource);
    }
    Ok((resources, metrics))
}

/// **The rows of one OTLP traces request** — the resources and the spans.
pub fn spans_of(request: &ExportTracesRequest) -> Result<(Vec<OtelResource>, Vec<OtelSpan>)> {
    let mut resources = Vec::new();
    let mut spans = Vec::new();
    for group in &request.resource_spans {
        let resource = resource_of(group.resource.as_ref(), group.schema_url.as_deref());
        for scope in &group.scope_spans {
            for span in &scope.spans {
                spans.push(span_of(&resource, scope.scope.as_ref(), span));
            }
        }
        resources.push(resource);
    }
    Ok((resources, spans))
}

/// **The rows of one OTLP profiles request** — the resources and the profiles.
pub fn profiles_of(
    request: &ExportProfilesRequest,
) -> Result<(Vec<OtelResource>, Vec<OtelProfile>)> {
    let mut resources = Vec::new();
    let mut profiles = Vec::new();
    for group in &request.resource_profiles {
        let resource = resource_of(group.resource.as_ref(), group.schema_url.as_deref());
        for scope in &group.scope_profiles {
            for profile in &scope.profiles {
                profiles.push(profile_of(&resource, scope.scope.as_ref(), profile));
            }
        }
        resources.push(resource);
    }
    Ok((resources, profiles))
}

/// **One profile, as we keep it.**
fn profile_of(resource: &OtelResource, scope: Option<&Scope>, profile: &Profile) -> OtelProfile {
    // **The scope's attributes come first** ⇒ ⇒ — they are the
    // instrumentation's own ⇒ ⇒ — and the profile's own attributes win ⇒ ⇒ ⇒
    // — the same rule the spans follow ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let mut attributes = Attributes::of(
        &scope
            .map(|scope| scope.attributes.clone())
            .unwrap_or_default(),
    );
    let own = Attributes::of(&profile.attributes);
    attributes.string.extend(own.string);
    attributes.number.extend(own.number);
    attributes.date.extend(own.date);
    OtelProfile {
        resource_id: resource.resource_id.clone(),
        scope_name: scope.and_then(|scope| scope.name.clone()),
        scope_version: scope.and_then(|scope| scope.version.clone()),
        // **The id is hex** ⇒ ⇒ — the same spelling the trace's ids use ⇒ ⇒ ⇒.
        profile_id: id_of(&profile.profile_id).unwrap_or_default(),
        start_timestamp: profile.time_nanos.unwrap_or(0),
        duration_nanos: profile.duration_nanos,
        period_type: period_type_json(profile.period_type.as_ref(), &profile.string_table),
        period: profile.period,
        comment: comment_json(&profile.comment_strindices, &profile.string_table),
        sample_type: value_types_json(&profile.sample_type, &profile.string_table),
        sample: samples_json(&profile.sample),
        profile_tables: tables_json(profile),
        original_payload_format: profile.original_payload_format.clone(),
        original_payload: profile.original_payload.clone(),
        dropped_attributes_count: profile.dropped_attributes_count.map(|count| count as i64),
        attributes,
    }
}

/// **A string of the profile's own table** ⇒ ⇒ — the index it points at ⇒ ⇒ ⇒.
fn string_at(strings: &[String], index: Option<i32>) -> Option<String> {
    let index = index?;
    if index < 0 {
        return None;
    }
    strings.get(index as usize).cloned()
}

/// **The kind of a value** ⇒ ⇒ — the strings it points at, made whole ⇒ ⇒ ⇒.
fn value_type_json(value: &ValueType, strings: &[String]) -> serde_json::Value {
    serde_json::json!({
        "type": string_at(strings, value.type_strindex),
        "unit": string_at(strings, value.unit_strindex),
        "aggregationTemporality": value.aggregation_temporality,
    })
}

/// **The kinds of the samples** ⇒ ⇒ — as they came, as JSON ⇒ ⇒ ⇒.
fn value_types_json(types: &[ValueType], strings: &[String]) -> Option<String> {
    if types.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = types
        .iter()
        .map(|value| value_type_json(value, strings))
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The kind of the events between the samples** ⇒ ⇒ — as JSON ⇒ ⇒ ⇒.
fn period_type_json(value: Option<&ValueType>, strings: &[String]) -> Option<String> {
    let value = value?;
    serde_json::to_string(&value_type_json(value, strings)).ok()
}

/// **The comments of a profile** ⇒ ⇒ — the strings they point at ⇒ ⇒ ⇒.
fn comment_json(indices: &[i32], strings: &[String]) -> Option<String> {
    if indices.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = indices
        .iter()
        .map(|index| match string_at(strings, Some(*index)) {
            Some(text) => serde_json::Value::String(text),
            None => serde_json::Value::Null,
        })
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The samples of a profile** ⇒ ⇒ — as they came, as JSON ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The numbers are text** ⇒ ⇒ — the values and the moments are
/// sixty-four bit numbers ⇒ ⇒ (they do not fit in a JSON number) ⇒ ⇒ ⇒ —
/// and the standard writes them as text too ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒.
fn samples_json(samples: &[Sample]) -> Option<String> {
    if samples.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = samples
        .iter()
        .map(|sample| {
            serde_json::json!({
                "locationsStartIndex": sample.locations_start_index,
                "locationsLength": sample.locations_length,
                "value": sample
                    .value
                    .iter()
                    .map(|value| value.to_string())
                    .collect::<Vec<String>>(),
                "attributeIndices": sample.attribute_indices,
                "linkIndex": sample.link_index,
                "timestampsUnixNano": sample
                    .timestamps_unix_nano
                    .iter()
                    .map(|moment| moment.to_string())
                    .collect::<Vec<String>>(),
            })
        })
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The tables of a profile** ⇒ ⇒ — as they came, as JSON ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The samples point into these tables by index** ⇒ ⇒ — so a profile
/// without them is a profile whose samples cannot be read ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒
/// ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn tables_json(profile: &Profile) -> Option<String> {
    let mut out = serde_json::Map::new();
    if !profile.string_table.is_empty() {
        out.insert(
            "stringTable".to_string(),
            serde_json::json!(profile.string_table),
        );
    }
    if !profile.location_table.is_empty() {
        out.insert(
            "locationTable".to_string(),
            serde_json::json!(profile.location_table),
        );
    }
    if !profile.location_indices.is_empty() {
        out.insert(
            "locationIndices".to_string(),
            serde_json::json!(profile.location_indices),
        );
    }
    if !profile.mapping_table.is_empty() {
        out.insert(
            "mappingTable".to_string(),
            serde_json::json!(profile.mapping_table),
        );
    }
    if !profile.function_table.is_empty() {
        out.insert(
            "functionTable".to_string(),
            serde_json::json!(profile.function_table),
        );
    }
    if !profile.attribute_table.is_empty() {
        out.insert(
            "attributeTable".to_string(),
            serde_json::json!(profile.attribute_table),
        );
    }
    if !profile.attribute_units.is_empty() {
        out.insert(
            "attributeUnits".to_string(),
            serde_json::json!(profile.attribute_units),
        );
    }
    if !profile.link_table.is_empty() {
        // **The ids are hex** ⇒ ⇒ — the same spelling the trace's ids use ⇒ ⇒
        // ⇒ — and the JSON encoding writes them as base64 ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒
        // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let links: Vec<serde_json::Value> = profile
            .link_table
            .iter()
            .map(|link| {
                serde_json::json!({
                    "traceId": id_of(&link.trace_id),
                    "spanId": id_of(&link.span_id),
                })
            })
            .collect();
        out.insert("linkTable".to_string(), serde_json::json!(links));
    }
    if out.is_empty() {
        return None;
    }
    serde_json::Value::Object(out).to_string().into()
}

/// **One span, as we keep it.**
fn span_of(resource: &OtelResource, scope: Option<&Scope>, span: &Span) -> OtelSpan {
    // **The scope's attributes come first** ⇒ ⇒ — they are the
    // instrumentation's own ⇒ ⇒ — and the span's own attributes win ⇒ ⇒ ⇒.
    let mut attributes = Attributes::of(
        &scope
            .map(|scope| scope.attributes.clone())
            .unwrap_or_default(),
    );
    let own = Attributes::of(&span.attributes);
    attributes.string.extend(own.string);
    attributes.number.extend(own.number);
    attributes.date.extend(own.date);
    OtelSpan {
        resource_id: resource.resource_id.clone(),
        scope_name: scope.and_then(|scope| scope.name.clone()),
        scope_version: scope.and_then(|scope| scope.version.clone()),
        trace_id: id_of(&span.trace_id).unwrap_or_default(),
        span_id: id_of(&span.span_id).unwrap_or_default(),
        parent_span_id: id_of(&span.parent_span_id),
        name: span.name.clone().unwrap_or_default(),
        kind: span_kind_of(span.kind).to_string(),
        start_timestamp: nanos(&span.start_time_unix_nano).unwrap_or(0),
        end_timestamp: nanos(&span.end_time_unix_nano),
        status_code: span.status.as_ref().and_then(|status| status.code).map(|code| code as i64),
        status_message: span.status.as_ref().and_then(|status| status.message.clone()),
        flags: span.flags.map(|flags| flags as i64),
        dropped_attributes_count: span.dropped_attributes_count.map(|count| count as i64),
        dropped_events_count: span.dropped_events_count.map(|count| count as i64),
        dropped_links_count: span.dropped_links_count.map(|count| count as i64),
        trace_state: span.trace_state.clone(),
        events: events_json(&span.events),
        links: links_json(&span.links),
        attributes,
    }
}

/// **The attributes, as one JSON object** — the text map and the number map
/// together ⇒ ⇒ — and the events and the links keep theirs that way ⇒ ⇒ ⇒.
fn attributes_json(attributes: &Attributes) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for (key, value) in &attributes.string {
        out.insert(key.clone(), serde_json::Value::String(value.clone()));
    }
    for (key, value) in &attributes.number {
        out.insert(key.clone(), serde_json::json!(value));
    }
    serde_json::Value::Object(out)
}

/// **The events of a span, as JSON** — as they came ⇒ ⇒.
fn events_json(events: &[SpanEvent]) -> Option<String> {
    if events.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = events
        .iter()
        .map(|event| {
            serde_json::json!({
                "time_unix_nano": event.time_unix_nano,
                "name": event.name,
                "attributes": attributes_json(&Attributes::of(&event.attributes)),
            })
        })
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The links of a span, as JSON** — as they came ⇒ ⇒.
fn links_json(links: &[SpanLink]) -> Option<String> {
    if links.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = links
        .iter()
        .map(|link| {
            serde_json::json!({
                "trace_id": link.trace_id,
                "span_id": link.span_id,
                "trace_state": link.trace_state,
                "attributes": attributes_json(&Attributes::of(&link.attributes)),
            })
        })
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The resource of a group** — its identity, its kind, and its attributes.
fn resource_of(resource: Option<&Resource>, schema_url: Option<&str>) -> OtelResource {
    let attributes = Attributes::of(
        &resource
            .map(|resource| resource.attributes.clone())
            .unwrap_or_default(),
    );
    // **The group's schema url is the standard's place for it** ⇒ ⇒ — the
    // resource itself has no such field ⇒ ⇒ ⇒ — and the one inside the
    // resource is kept as a fallback ⇒ ⇒ (a producer that puts it there is
    // not wrong, only unusual) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let schema_url = schema_url
        .map(|url| url.to_string())
        .or_else(|| resource.and_then(|resource| resource.schema_url.clone()));
    let kind = kind_of(&attributes);
    let mut known = BTreeMap::new();
    for name in attributes.string.keys().chain(attributes.number.keys()) {
        if let Some(column) = column_of(name) {
            if let Some(value) = attributes.text_of(name) {
                known.insert(column.to_string(), value);
            }
        }
    }
    OtelResource {
        resource_id: resource_id(&attributes, schema_url.as_deref()),
        dropped_attributes_count: resource
            .and_then(|resource| resource.dropped_attributes_count)
            .map(|count| count as i64),
        kind: kind.to_string(),
        schema_url,
        attributes,
        known,
    }
}

/// **One log record, as we keep it.**
fn log_of(resource: &OtelResource, scope: Option<&Scope>, record: &LogRecord) -> OtelLog {
    // **The scope's attributes come first** ⇒ ⇒ — they are the
    // instrumentation's own ⇒ ⇒ — and the record's own attributes win ⇒ ⇒
    // ⇒ — the same rule the spans follow ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let mut attributes = Attributes::of(
        &scope
            .map(|scope| scope.attributes.clone())
            .unwrap_or_default(),
    );
    let own = Attributes::of(&record.attributes);
    attributes.string.extend(own.string);
    attributes.number.extend(own.number);
    attributes.date.extend(own.date);
    // **The bones and the skin** are lifted out of the maps ⇒ ⇒ — into their
    // own columns ⇒ ⇒ ⇒.
    let state = attributes.string.remove("state");
    let state_from = attributes.string.remove("state_from");
    let state_to = attributes.string.remove("state_to");
    let comment = attributes.string.remove("comment");
    OtelLog {
        resource_id: resource.resource_id.clone(),
        scope_name: scope.and_then(|scope| scope.name.clone()),
        scope_version: scope.and_then(|scope| scope.version.clone()),
        timestamp: nanos(&record.time_unix_nano).unwrap_or(0),
        observed_timestamp: nanos(&record.observed_time_unix_nano),
        severity_number: record.severity_number.map(|number| number as i64),
        severity_text: record.severity_text.clone(),
        body: body_of(&record.body),
        trace_id: id_of(&record.trace_id),
        span_id: id_of(&record.span_id),
        flags: record.flags.map(|flags| flags as i64),
        event_name: record.event_name.clone(),
        dropped_attributes_count: record.dropped_attributes_count.map(|count| count as i64),
        attributes,
        state,
        state_from,
        state_to,
        comment,
    }
}

/// **The points of one metric, as we keep them.**
fn metric_of(resource: &OtelResource, scope: Option<&Scope>, metric: &Metric) -> Vec<OtelMetric> {
    let mut out = Vec::new();
    let scope_name = scope.and_then(|scope| scope.name.clone());
    let scope_version = scope.and_then(|scope| scope.version.clone());

    let mut push = |kind: &str, timestamp: Option<String>, attributes: Attributes, point: Point| {
        out.push(OtelMetric {
            resource_id: resource.resource_id.clone(),
            scope_name: scope_name.clone(),
            scope_version: scope_version.clone(),
            name: metric.name.clone(),
            kind: kind.to_string(),
            timestamp: nanos(&timestamp).unwrap_or(0),
            value: point.value,
            unit: metric.unit.clone(),
            is_monotonic: point.is_monotonic,
            count: point.count,
            sum: point.sum,
            min: point.min,
            max: point.max,
            buckets: point.buckets,
            description: metric.description.clone(),
            aggregation_temporality: point.aggregation_temporality,
            start_timestamp: point.start_timestamp,
            scale: point.scale,
            zero_count: point.zero_count,
            negative_buckets: point.negative_buckets,
            quantiles: point.quantiles,
            flags: point.flags,
            exemplars: exemplars_json(&point.exemplars),
            attributes,
        });
    };

    if let Some(gauge) = &metric.gauge {
        for point in &gauge.data_points {
            push(
                "gauge",
                point.time_unix_nano.clone(),
                point_attributes(scope, &point.attributes),
                Point {
                    value: point.as_double.or(point.as_int.map(|value| value as f64)),
                    start_timestamp: nanos(&point.start_time_unix_nano),
                    flags: point.flags.map(|flags| flags as i64),
                    exemplars: point.exemplars.clone(),
                    ..Point::default()
                },
            );
        }
    }
    if let Some(sum) = &metric.sum {
        for point in &sum.data_points {
            push(
                "sum",
                point.time_unix_nano.clone(),
                point_attributes(scope, &point.attributes),
                Point {
                    value: point.as_double.or(point.as_int.map(|value| value as f64)),
                    is_monotonic: sum.is_monotonic,
                    start_timestamp: nanos(&point.start_time_unix_nano),
                    aggregation_temporality: temporality_of(sum.aggregation_temporality),
                    flags: point.flags.map(|flags| flags as i64),
                    exemplars: point.exemplars.clone(),
                    ..Point::default()
                },
            );
        }
    }
    if let Some(histogram) = &metric.histogram {
        for point in &histogram.data_points {
            let mut buckets = BTreeMap::new();
            for (index, count) in point.bucket_counts.iter().enumerate() {
                let bound = point
                    .explicit_bounds
                    .get(index)
                    .copied()
                    .unwrap_or(index as f64);
                buckets.insert(bound.to_string(), *count as f64);
            }
            push(
                "histogram",
                point.time_unix_nano.clone(),
                point_attributes(scope, &point.attributes),
                Point {
                    count: point.count.map(|count| count as i64),
                    sum: point.sum,
                    min: point.min,
                    max: point.max,
                    buckets,
                    start_timestamp: nanos(&point.start_time_unix_nano),
                    aggregation_temporality: temporality_of(histogram.aggregation_temporality),
                    flags: point.flags.map(|flags| flags as i64),
                    exemplars: point.exemplars.clone(),
                    ..Point::default()
                },
            );
        }
    }
    if let Some(histogram) = &metric.exponential_histogram {
        for point in &histogram.data_points {
            let mut buckets = BTreeMap::new();
            if let Some(positive) = &point.positive {
                for (index, count) in positive.bucket_counts.iter().enumerate() {
                    buckets.insert(index.to_string(), *count as f64);
                }
            }
            // **The negative buckets have their own map** ⇒ ⇒ — the positive
            // ones are with the other buckets ⇒ ⇒ ⇒.
            let mut negative = BTreeMap::new();
            if let Some(negative_buckets) = &point.negative {
                for (index, count) in negative_buckets.bucket_counts.iter().enumerate() {
                    negative.insert(index.to_string(), *count as f64);
                }
            }
            push(
                "exponential_histogram",
                point.time_unix_nano.clone(),
                point_attributes(scope, &point.attributes),
                Point {
                    count: point.count.map(|count| count as i64),
                    sum: point.sum,
                    min: point.min,
                    max: point.max,
                    buckets,
                    start_timestamp: nanos(&point.start_time_unix_nano),
                    aggregation_temporality: temporality_of(histogram.aggregation_temporality),
                    scale: point.scale.map(|scale| scale as i64),
                    zero_count: point.zero_count.map(|count| count as i64),
                    negative_buckets: negative,
                    flags: point.flags.map(|flags| flags as i64),
                    exemplars: point.exemplars.clone(),
                    ..Point::default()
                },
            );
        }
    }
    if let Some(summary) = &metric.summary {
        for point in &summary.data_points {
            push(
                "summary",
                point.time_unix_nano.clone(),
                point_attributes(scope, &point.attributes),
                Point {
                    count: point.count.map(|count| count as i64),
                    sum: point.sum,
                    // **The quantiles** ⇒ ⇒ — where they are and what they
                    // are ⇒ ⇒ ⇒ — and without them a summary is two numbers
                    // ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                    quantiles: point
                        .quantile_values
                        .iter()
                        .filter_map(|quantile| {
                            let at = quantile.quantile?;
                            let value = quantile.value?;
                            Some((at.to_string(), value))
                        })
                        .collect(),
                    start_timestamp: nanos(&point.start_time_unix_nano),
                    flags: point.flags.map(|flags| flags as i64),
                    ..Point::default()
                },
            );
        }
    }
    out
}

/// **The exemplars of a point** ⇒ ⇒ — as JSON, the way they came ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The trace and the span are hex** ⇒ ⇒ — the same spelling our
/// columns use ⇒ ⇒ ⇒ — and the value keeps its number ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn exemplars_json(exemplars: &[Exemplar]) -> Option<String> {
    if exemplars.is_empty() {
        return None;
    }
    let list: Vec<serde_json::Value> = exemplars
        .iter()
        .map(|exemplar| {
            serde_json::json!({
                "trace_id": exemplar.trace_id,
                "span_id": exemplar.span_id,
                "time_unix_nano": exemplar.time_unix_nano,
                "value": exemplar.as_double.or(exemplar.as_int.map(|value| value as f64)),
                "filtered_attributes": attributes_json(&Attributes::of(&exemplar.filtered_attributes)),
            })
        })
        .collect();
    serde_json::to_string(&list).ok()
}

/// **The temporality of an aggregation** ⇒ ⇒ — OTel's own numbers: `0`
/// unset · `1` delta · `2` cumulative ⇒ ⇒ ⇒.
fn temporality_of(temporality: Option<i32>) -> Option<String> {
    match temporality {
        Some(1) => Some("delta".to_string()),
        Some(2) => Some("cumulative".to_string()),
        _ => None,
    }
}

/// **The point of a metric** — the fields the kinds share.
#[derive(Debug, Default)]
struct Point {
    value: Option<f64>,
    is_monotonic: Option<bool>,
    count: Option<i64>,
    sum: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
    buckets: BTreeMap<String, f64>,
    /// **The window the point counts** ⇒ ⇒ — when it began ⇒ ⇒ ⇒.
    start_timestamp: Option<i64>,
    /// **The temporality** ⇒ ⇒ — `delta` or `cumulative` ⇒ ⇒ ⇒.
    aggregation_temporality: Option<String>,
    /// **The exponential histogram's scale** ⇒ ⇒ ⇒.
    scale: Option<i64>,
    /// **The zeroes** ⇒ ⇒ ⇒.
    zero_count: Option<i64>,
    /// **The negative buckets** ⇒ ⇒ ⇒.
    negative_buckets: BTreeMap<String, f64>,
    /// **The summary's quantiles** ⇒ ⇒ ⇒.
    quantiles: BTreeMap<String, f64>,
    /// **The point's flags** ⇒ ⇒ ⇒.
    flags: Option<i64>,
    /// **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
    exemplars: Vec<Exemplar>,
}

// --------------------------------------------------------------------------------------
// The questions, and the answers
// --------------------------------------------------------------------------------------

/// **The severity an error has** — OTel's own numbers.
///
/// OTel numbers the severities in fours: TRACE is 1 to 4, DEBUG is 5 to 8,
/// INFO is 9 to 12, WARN is 13 to 16, ERROR is 17 to 20 and FATAL is 21 to 24.
/// ⇒ ⇒ **An error is 17 or more** ⇒ ⇒ — and that is the one number the
/// dashboard counts.
pub const ERROR_SEVERITY: i32 = 17;

/// **The status of a span that failed** ⇒ ⇒ — OTel's own number for it ⇒ ⇒
/// ⇒ — and it is not the same number as the severity ⇒ ⇒ ⇒ — a span's
/// status says whether the request failed, not how loud it was ⇒ ⇒ ⇒.
pub const ERROR_STATUS: i64 = 2;

/// **A question about the telemetry** — the window, the filters, and the shape
/// of the answer.
///
/// **The moments are nanoseconds** ⇒ ⇒ — OTel's own unit, and the unit the
/// tables keep ⇒ ⇒ ⇒. ⇒ ⇒ The window the API takes is in milliseconds ⇒ ⇒
/// (the web's own unit) ⇒ ⇒ ⇒, and the conversion happens where the window
/// is read ⇒ ⇒ ⇒.
#[derive(Debug, Clone)]
pub struct OtelQuery {
    /// The org the telemetry belongs to.
    pub org_id: String,
    /// The start of the window — nanoseconds, inclusive.
    pub start_nanos: i64,
    /// The end of the window — nanoseconds, exclusive.
    pub end_nanos: i64,
    /// **The width of one time bucket** — nanoseconds.
    ///
    /// **The bucket is an absolute multiple of this width** ⇒ ⇒ — the width
    /// is counted from the epoch, not from the start of the window ⇒ ⇒ ⇒ —
    /// so the buckets of two resources line up, and so do the buckets of two
    /// requests ⇒ ⇒ ⇒.
    pub bucket_nanos: i64,
    /// **Only these resources** ⇒ ⇒ — the ids, more than one ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **A list, not one** ⇒ ⇒ — a service is a set of pods ⇒ ⇒ ⇒ — and
    /// the pods are the resources ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub resource_ids: Vec<String>,
    /// **Only the records of these severities** — the numbers themselves.
    ///
    /// ⇒ ⇒ **A list, not a range** ⇒ ⇒ — the reader picks whole bands
    /// (INFO · WARN · ERROR) ⇒ ⇒ ⇒ — and "INFO and ERROR" is not a range:
    /// a range would bring WARN along with it ⇒ ⇒ ⇒ ⇒.
    pub severities: Vec<i32>,
    /// Only the records whose body has this text in it.
    pub text: Option<String>,
    /// **Only the records of this trace** ⇒ ⇒ — one request's chain ⇒ ⇒ ⇒.
    pub trace_id: Option<String>,
    /// The metric the question is about.
    pub metric_name: Option<String>,
    /// **The attribute the metric's series are grouped by** — `http.route`
    /// and the like.
    pub group_by: Option<String>,
    /// How many rows to give back.
    pub limit: i64,
    /// **The cursor** — only the rows that are older than this.
    ///
    /// ⇒ ⇒ **The log table has no row id** ⇒ ⇒ — so two records of the same
    /// nanosecond cannot be told apart ⇒ ⇒ ⇒ — and the page that follows
    /// starts after both of them ⇒ ⇒ ⇒.
    pub before_nanos: Option<i64>,
    /// **The reader's own conditions** — the filter's words, read.
    ///
    /// ⇒ ⇒ **They are read once** ⇒ ⇒ — and they are kept here ⇒ ⇒ ⇒ — so
    /// the page of records and the counts of the facet are asked the same
    /// question ⇒ ⇒ ⇒.
    pub conditions: Vec<crate::service::otel_filter::Condition>,
    /// **The signal the facet is about** — the logs, the spans, the metrics
    /// or the profiles.
    pub facet_signal: Option<crate::service::otel_filter::Signal>,
    /// **The attribute the facet groups by** — and it has to be one the white
    /// list has.
    pub facet_attribute: Option<String>,
    /// **The cluster's service** — the name of the entity the trace belongs
    /// to.
    pub cluster_service: Option<String>,
    /// **The cluster's environment** — the name of the environment the trace
    /// was taken in.
    pub cluster_environment: Option<String>,
}

impl OtelQuery {
    /// A question about one org's telemetry.
    pub fn new(
        org_id: &str,
        start_nanos: i64,
        end_nanos: i64,
        bucket_nanos: i64,
    ) -> Self {
        Self {
            org_id: org_id.to_string(),
            start_nanos,
            end_nanos,
            bucket_nanos,
            resource_ids: Vec::new(),
            severities: Vec::new(),
            text: None,
            trace_id: None,
            metric_name: None,
            group_by: None,
            limit: 100,
            before_nanos: None,
            conditions: Vec::new(),
            facet_signal: None,
            facet_attribute: None,
            cluster_service: None,
            cluster_environment: None,
        }
    }
}

/// **One value of a facet** — the value, and how many records carry it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelFacet {
    /// The value of the attribute.
    pub value: String,
    /// How many records carry it.
    pub records: i64,
}

/// **One trace** — the chain of one request, and what is known about it.
///
/// ⇒ ⇒ **The trace's own name** ⇒ ⇒ — the root span's name ⇒ ⇒ ⇒ — and the
/// service it belongs to ⇒ ⇒ ⇒ — because a reader who does not know the
/// trace's id needs something to recognise it by ⇒ ⇒ ⇒.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelTrace {
    /// The trace's id — the hex of OTel's sixteen bytes.
    pub trace_id: String,
    /// **The cluster's service** — the name the resource carries.
    pub service: String,
    /// **The cluster's environment** — the name the resource carries.
    pub environment: String,
    /// The root span's name.
    pub name: String,
    /// When the chain began — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub started: i64,
    /// When the chain ended — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub ended: i64,
    /// How many spans the chain has.
    pub spans: i64,
    /// How many of them failed.
    pub errors: i64,
}

/// **A window of the comparison** — the two moments.
///
/// ⇒ ⇒ **The moments go over the wire as text** ⇒ ⇒ — the nanoseconds do
/// not fit in a JSON number ⇒ ⇒ ⇒ — and that is what OTLP does with its own
/// 64-bit integers ⇒ ⇒ ⇒.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelWindow {
    /// The start of the window — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub start: i64,
    /// The end of the window — nanoseconds.
    #[serde(serialize_with = "nanos_as_text")]
    pub end: i64,
}

/// **One value of the comparison** — what it is now, what it was, and the
/// difference.
///
/// ⇒ ⇒ **The change is the whole point** ⇒ ⇒ — "what did this window have
/// that the last one did not" ⇒ ⇒ ⇒ — so the two counts are here too, and
/// the reader can see what the difference is made of ⇒ ⇒ ⇒.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelCompare {
    /// The value of the attribute.
    pub value: String,
    /// How many records carry it in this window.
    pub now: i64,
    /// How many carried it in the window before.
    pub before: i64,
    /// **The difference** — `now` minus `before`.
    pub change: i64,
}

/// **The number as text** — the same on every engine.
///
/// ⇒ ⇒ **The engines spell a number differently** ⇒ ⇒ — DuckDB says `500.0`
/// and ClickHouse says `500` ⇒ ⇒ ⇒ — so the number is made whole again here
/// ⇒ ⇒ ⇒ — and the facet's answer is the same everywhere ⇒ ⇒ ⇒.
pub fn number_text(value: &str) -> String {
    match value.parse::<f64>() {
        Ok(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
            format!("{}", number as i64)
        }
        Ok(number) => format!("{number}"),
        Err(_) => value.to_string(),
    }
}

/// **The value of a facet** — the text as it is, or the number made whole
/// again.
pub fn facet_value(
    signal: crate::service::otel_filter::Signal,
    attribute: &str,
    value: &str,
) -> String {
    match crate::service::otel_filter::map_of(signal, attribute) {
        Some("attrs_number") => number_text(value),
        _ => value.to_string(),
    }
}

/// **Is this a name we may put in a statement?**
///
/// **The attribute's key goes into the SQL as a literal** ⇒ ⇒ — the engines
/// have no way to bind the key of a map ⇒ ⇒ — so it has to be a name and
/// nothing else ⇒ ⇒ ⇒: letters, digits, the dot, the dash, the underscore
/// ⇒ ⇒.
pub fn is_attribute_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// **The counts of one resource** — over the window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelResourceCount {
    /// The resource the records are about.
    pub resource_id: String,
    /// How many records it has.
    pub logs: i64,
    /// How many of them are errors.
    pub errors: i64,
}

/// **The counts of one time bucket** — over the window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelBucket {
    /// The start of the bucket — nanoseconds.
    ///
    /// **It is an absolute multiple of the bucket's width** ⇒ ⇒ — the epoch is
    /// the zero of the count ⇒ ⇒ ⇒.
    #[serde(serialize_with = "nanos_as_text")]
    pub at_nanos: i64,
    /// How many records fall in it.
    pub logs: i64,
    /// How many of them are errors.
    pub errors: i64,
}

/// **The counts of one severity** — over the window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelSeverityCount {
    /// The severity's number — OTel's own.
    pub severity_number: Option<i32>,
    /// The severity's text — `ERROR` and the like.
    pub severity_text: Option<String>,
    /// How many records have it.
    pub logs: i64,
}

/// **One bucket of one resource.**
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelResourceBucket {
    pub resource_id: String,
    pub bucket: OtelBucket,
}

/// **The overview of a window** — the three counts the first screen wants.
///
/// **The totals are not a statement of their own** ⇒ ⇒ — they are the
/// per-resource counts, added up ⇒ ⇒ ⇒ — so the two can never disagree
/// ⇒ ⇒ ⇒.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct OtelOverview {
    /// Per resource.
    pub resources: Vec<OtelResourceCount>,
    /// Per resource, per bucket.
    pub buckets: Vec<OtelResourceBucket>,
    /// Per severity.
    pub severities: Vec<OtelSeverityCount>,
}

impl OtelOverview {
    /// **The totals of the window** — the records, the errors, the resources.
    pub fn totals(&self) -> (i64, i64, i64) {
        let logs: i64 = self.resources.iter().map(|row| row.logs).sum();
        let errors: i64 = self.resources.iter().map(|row| row.errors).sum();
        (logs, errors, self.resources.len() as i64)
    }

    /// **The buckets of one resource** — in the order they came.
    pub fn buckets_of(&self, resource_id: &str) -> Vec<OtelBucket> {
        self.buckets
            .iter()
            .filter(|row| row.resource_id == resource_id)
            .map(|row| row.bucket.clone())
            .collect()
    }
}

/// **One point of a series** — a bucket of a metric.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelSeriesPoint {
    /// The start of the bucket — nanoseconds.
    #[serde(rename = "at")]
    #[serde(serialize_with = "nanos_as_text")]
    pub at_nanos: i64,
    /// **How many observations the bucket holds.**
    ///
    /// ⇒ ⇒ A gauge's point is one observation ⇒ ⇒; a histogram's point is
    /// as many as its own count says ⇒ ⇒ ⇒.
    pub count: i64,
    /// **Their total.**
    pub sum: f64,
    /// **The smallest of them.**
    pub min: f64,
    /// **The exemplars** ⇒ ⇒ — the traces the points stand for ⇒ ⇒ ⇒ — as
    /// ⇒ ⇒ the JSON text they are kept in ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exemplars: Option<String>,
    /// **The largest of them.**
    pub max: f64,
}

/// **One row of a series** — a bucket, a resource, and the value of the
/// attribute the series are grouped by.
#[derive(Debug, Clone)]
pub struct OtelSeriesRow {
    pub at_nanos: i64,
    pub resource_id: String,
    /// The value of the attribute — empty when the series are not grouped.
    pub value: String,
    /// **The metric's kind** — the same in every row of the metric.
    pub kind: Option<String>,
    /// **The metric's unit** — the same in every row of the metric.
    pub unit: Option<String>,
    pub count: i64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
    /// **The exemplars of the bucket** ⇒ ⇒ — the traces the points stand for ⇒
    /// ⇒ ⇒ — as the JSON text they are kept in ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub exemplars: Option<String>,
}

/// **One series** — a resource, and the value of the attribute.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelSeries {
    /// **The key of the series** — `http.route=/cart`, or empty when the
    /// series are not grouped by an attribute.
    pub key: String,
    /// The resource the points are about.
    pub resource_id: String,
    /// The points — one per bucket, oldest first.
    pub buckets: Vec<OtelSeriesPoint>,
}

/// **The key of a series** — the attribute's name and its value.
pub fn series_key(group_by: Option<&str>, value: &str) -> String {
    match group_by {
        Some(group) => format!("{group}={value}"),
        None => String::new(),
    }
}

/// **The rows of a series, folded** — one series per resource and per value.
///
/// **The folding is here, not in the engines** ⇒ ⇒ — so the four of them
/// give the same series in the same order ⇒ ⇒ ⇒.
pub fn fold_series(group_by: Option<&str>, rows: Vec<OtelSeriesRow>) -> Vec<OtelSeries> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut buckets: std::collections::HashMap<(String, String), Vec<OtelSeriesPoint>> =
        std::collections::HashMap::new();
    for row in rows {
        let key = (row.resource_id.clone(), row.value.clone());
        if !buckets.contains_key(&key) {
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(OtelSeriesPoint {
            at_nanos: row.at_nanos,
            count: row.count,
            sum: row.sum,
            min: row.min,
            max: row.max,
            exemplars: row.exemplars,
        });
    }
    order
        .into_iter()
        .map(|(resource_id, value)| {
            let points = buckets
                .remove(&(resource_id.clone(), value.clone()))
                .unwrap_or_default();
            OtelSeries {
                key: series_key(group_by, &value),
                resource_id,
                buckets: points,
            }
        })
        .collect()
}

/// **The names of the metrics** — over the window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelMetricName {
    /// The metric's name — `http.server.duration` and the like.
    pub name: String,
    /// The kind — `gauge` · `sum` · `histogram` and the like.
    pub kind: Option<String>,
    /// The unit — `ms`, `By`, and the like.
    pub unit: Option<String>,
    /// How many points the metric has.
    pub points: i64,
    /// How many resources report it.
    pub resources: i64,
}

/// **One row the full-text search found** — and the body it stands for.
///
/// ⇒ ⇒ **The body is not in the index** ⇒ ⇒ — it is fetched from the shard
/// ⇒ ⇒ ⇒ (the index says which row) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OtelSearchHit {
    /// **How well it matched.**
    pub score: f32,
    /// **When it happened** — nanoseconds.
    pub moment: i64,
    /// **How bad it is.**
    pub severity: Option<i64>,
    /// **The span's status** — its own column.
    pub status: Option<i64>,
    /// **What it is** — a log or a span.
    pub kind: Option<String>,
    /// **The route it went to.**
    pub route: Option<String>,
    /// **The resource it is about.**
    pub resource_id: Option<String>,
    /// **The chain it belongs to.**
    pub trace_id: Option<String>,
    /// **The day it is from.**
    pub day: Option<String>,
    /// **The body** — fetched from the shard.
    pub body: Option<String>,
    /// **When the index that found it was built** — seconds since the epoch.
    pub built_at: Option<i64>,
}
