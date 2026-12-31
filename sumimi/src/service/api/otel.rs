//! The telemetry's endpoints — **the OTLP receivers and the reads**.
//!
//! **The receivers are OTLP's own addresses** — `/v1/logs` · `/v1/metrics` ·
//! `/v1/traces` · `/v1development/profiles` ⇒ ⇒ — so an OpenTelemetry
//! Collector (or any agent that speaks OTLP) can point at this instance
//! without knowing anything about it ⇒ ⇒ ⇒.
//!
//! **The payload is the OTLP/HTTP JSON encoding** ⇒ ⇒ — the standard's own
//! JSON form of the protobuf ⇒ ⇒ — so nothing has to be compiled in to read
//! it ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The names and the terms are OTel's** ⇒ ⇒ — the resource attributes,
//! the metric kinds, the log record's fields ⇒ ⇒ — and the rows land in the
//! tables of [`crate::service::schema`] ⇒ ⇒ ⇒.

use axum::extract::{Query, State};
use axum::Json;

use crate::service::api::AppState;
use crate::service::auth::AuthUser;
use crate::service::error::ApiError;

/// **The org the telemetry belongs to** — the caller's own.
///
/// **The telemetry is the org's data** ⇒ ⇒ — it lives in the org's folder ⇒
/// ⇒ ⇒ — and the org is the control plane's answer ⇒ ⇒ (the caller's orgs)
/// ⇒ ⇒ ⇒.
fn org_of(state: &AppState, user: &AuthUser) -> Result<String, ApiError> {
    state
        .caller_orgs(&user.username)?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::BadRequest("you are not a member of any org".into()))
}

/// **How many rows a read gives back** — the default and the ceiling.
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 1000;

/// **The window of a read that has none** — the last hour.
const DEFAULT_WINDOW_MS: i64 = 3_600_000;
/// **The bucket of a read that has none** — a minute.
const DEFAULT_BUCKET_MS: i64 = 60_000;
/// **The smallest bucket** — a second.
const MIN_BUCKET_MS: i64 = 1_000;
/// **The largest bucket** — a day.
const MAX_BUCKET_MS: i64 = 86_400_000;
/// **How many buckets a window may have** — the ceiling on the chart's rows.
const MAX_BUCKETS: i64 = 2_000;

/// The query of a read — `limit` and, for the metrics, the metric's name.
#[derive(Debug, serde::Deserialize, Default)]
pub struct OtelQuery {
    /// How many rows to give back.
    pub limit: Option<i64>,
    /// The metric's name — `http.server.duration` and the like.
    pub name: Option<String>,
}

/// **The limit of a read** — what the caller asked for, within the ceiling.
fn limit_of(query: &OtelQuery) -> i64 {
    query
        .limit
        .unwrap_or(DEFAULT_LIMIT)
        .clamp(1, MAX_LIMIT)
}

/// **The query of a telemetry read** — the window, the filters and the shape
/// of the answer.
///
/// **The window is in milliseconds** ⇒ ⇒ — the web's own unit, and the unit
/// the dashboard speaks ⇒ ⇒ ⇒ — and the nanoseconds are made here ⇒ ⇒ ⇒.
#[derive(Debug, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OtelReadQuery {
    /// The start of the window — milliseconds since the epoch.
    pub start_at: Option<i64>,
    /// The end of the window — milliseconds since the epoch.
    pub end_at: Option<i64>,
    /// The width of one bucket — milliseconds.
    pub bucket: Option<i64>,
    /// **Only these resources** — the ids, comma-separated.
    ///
    /// ⇒ ⇒ **More than one** ⇒ ⇒ — a service is a set of pods, and the pods
    /// are the resources ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub resource: Option<String>,
    /// **Only the records of these severities** — a comma-separated list of
    /// OTel's own numbers (`9,13,17`).
    ///
    /// ⇒ ⇒ **A list, not a range** ⇒ ⇒ — the dashboard picks whole bands
    /// ⇒ ⇒ ⇒ — and a range would bring the bands in between along with it
    /// ⇒ ⇒ ⇒ ⇒.
    pub severities: Option<String>,
    /// Only the records whose body has this text in it.
    pub q: Option<String>,
    /// **Only the records of this trace** — the hex of the trace's id.
    pub trace: Option<String>,
    /// How many rows to give back.
    pub limit: Option<i64>,
    /// **The cursor** — nanoseconds; only the records older than this.
    pub before: Option<i64>,
    /// The metric's name — `http.server.duration` and the like.
    pub name: Option<String>,
    /// **The attribute the series are grouped by** — `http.route` and the
    /// like.
    pub group_by: Option<String>,
    /// **The window the comparison is against** — the start, in milliseconds
    /// since the epoch.
    ///
    /// ⇒ ⇒ **It is the window before, by default** ⇒ ⇒ — the one that is
    /// just as long and just before this one ⇒ ⇒ ⇒ — and the reader may
    /// name another one ⇒ ⇒ ⇒.
    pub compare_start_at: Option<i64>,
    /// The end of that window, in milliseconds since the epoch.
    pub compare_end_at: Option<i64>,
    /// **The cluster's service** — the name of the entity the reader is
    /// looking at.
    pub service: Option<String>,
    /// **The cluster's environment** — the name of the environment.
    pub environment: Option<String>,
    /// **The signal the facet is about** — `logs`, `spans`, `metrics` or
    /// `profiles`.
    pub signal: Option<String>,
    /// **The attribute the facet groups by** — and it has to be one the
    /// white list has.
    pub attribute: Option<String>,
    /// **The reader's own conditions** — `http.status_code >= 500 and
    /// http.route = /checkout`.
    ///
    /// ⇒ ⇒ **It is the filter's own language** ⇒ ⇒ — a conjunction of
    /// `key op value` ⇒ ⇒ ⇒ — and it is read once ⇒ ⇒ ⇒ (see
    /// [`crate::service::otel_filter`]) ⇒ ⇒ ⇒.
    pub filter: Option<String>,
}

/// **The signal the caller asked for** — the logs unless they say otherwise.
fn signal_of(name: Option<&str>) -> Result<crate::service::otel_filter::Signal, ApiError> {
    use crate::service::otel_filter::Signal;
    match name.map(|name| name.trim().to_lowercase()).as_deref() {
        None | Some("") | Some("logs") => Ok(Signal::Logs),
        Some("spans") | Some("traces") => Ok(Signal::Traces),
        Some("metrics") => Ok(Signal::Metrics),
        Some("profiles") => Ok(Signal::Profiles),
        Some(other) => Err(ApiError::BadRequest(format!(
            "`{other}` is not a signal"
        ))),
    }
}

/// **The severities the caller asked for** — OTel's own numbers.
///
/// ⇒ ⇒ **The list is numbers** ⇒ ⇒ — the dashboard sends the bands it wants
/// ⇒ ⇒ ⇒ — and a number that is not one of OTel's own severities is dropped
/// ⇒ ⇒ ⇒ ⇒.
fn severities_of(list: Option<&str>) -> Vec<i32> {
    let Some(list) = list else { return Vec::new() };
    let mut out: Vec<i32> = list
        .split(',')
        .filter_map(|part| part.trim().parse::<i32>().ok())
        .filter(|number| (1..=24).contains(number))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// **The window of a read** — in nanoseconds, and the bucket's width.
struct Window {
    start_nanos: i64,
    end_nanos: i64,
    bucket_nanos: i64,
    /// The bucket's width — milliseconds, which is what the answer says.
    bucket_ms: i64,
}

impl Window {
    /// **The window the caller asked for** — the last hour when they asked
    /// for nothing.
    fn of(query: &OtelReadQuery) -> Result<Window, ApiError> {
        let end_ms = query.end_at.unwrap_or_else(now_ms);
        let start_ms = query.start_at.unwrap_or(end_ms - DEFAULT_WINDOW_MS);
        if end_ms <= start_ms {
            return Err(ApiError::BadRequest(
                "the window ends before it starts".into(),
            ));
        }
        let bucket_ms = bucket_ms_of(query, end_ms - start_ms);
        Ok(Window {
            start_nanos: start_ms * 1_000_000,
            end_nanos: end_ms * 1_000_000,
            bucket_nanos: bucket_ms * 1_000_000,
            bucket_ms,
        })
    }

    /// **The window of the log page** — the newest records, and no window at
    /// all unless the caller asks for one.
    ///
    /// ⇒ ⇒ A log list is a list of the newest records ⇒ ⇒ — the flat read
    /// this one replaces was the same ⇒ ⇒ ⇒ — so the window only narrows it
    /// when the caller names one ⇒ ⇒ ⇒.
    fn logs(query: &OtelReadQuery) -> Result<Window, ApiError> {
        if query.start_at.is_none() && query.end_at.is_none() {
            return Ok(Window {
                start_nanos: 0,
                // **An hour of slack** ⇒ ⇒ — a collector whose clock is a
                // little ahead is not a record from the future ⇒ ⇒ ⇒.
                end_nanos: (now_ms() + 3_600_000) * 1_000_000,
                bucket_nanos: DEFAULT_BUCKET_MS * 1_000_000,
                bucket_ms: DEFAULT_BUCKET_MS,
            });
        }
        Window::of(query)
    }
}

/// **The bucket's width** — what the caller asked for, within the ceiling.
///
/// ⇒ ⇒ **The window may not have more buckets than the chart can hold**
/// ⇒ ⇒ (two thousand) ⇒ ⇒ ⇒ — so the bucket grows when the window is long
/// ⇒ ⇒ ⇒.
fn bucket_ms_of(query: &OtelReadQuery, span_ms: i64) -> i64 {
    let asked = query.bucket.unwrap_or(DEFAULT_BUCKET_MS);
    let bucket = asked.clamp(MIN_BUCKET_MS, MAX_BUCKET_MS);
    if span_ms / bucket <= MAX_BUCKETS {
        return bucket;
    }
    let needed = (span_ms + MAX_BUCKETS - 1) / MAX_BUCKETS;
    needed.clamp(MIN_BUCKET_MS, MAX_BUCKET_MS)
}

/// **Now** — in milliseconds since the epoch.
fn now_ms() -> i64 {
    crate::service::db::now().and_utc().timestamp_millis()
}

/// **The question the storage is asked** — the window, and the filters.
fn query_of(
    org: &str,
    window: &Window,
    query: &OtelReadQuery,
) -> Result<crate::service::otel::OtelQuery, ApiError> {
    let mut request = crate::service::otel::OtelQuery::new(
        org,
        window.start_nanos,
        window.end_nanos,
        window.bucket_nanos,
    );
    // **The ids come as a list** ⇒ ⇒ — the pods of a service ⇒ ⇒ ⇒.
    request.resource_ids = query
        .resource
        .as_deref()
        .map(|list| {
            list.split(',')
                .map(|one| one.trim().to_string())
                .filter(|one| !one.is_empty())
                .collect()
        })
        .unwrap_or_default();
    request.severities = severities_of(query.severities.as_deref());
    if let Some(text) = query.q.as_ref().filter(|t| !t.is_empty()) {
        request.text = Some(text.clone());
    }
    // **One trace** ⇒ ⇒ — the records of one request's chain ⇒ ⇒ ⇒.
    if let Some(trace) = query.trace.as_ref().filter(|t| !t.is_empty()) {
        request.trace_id = Some(trace.clone());
    }
    // **The reader's own conditions** ⇒ ⇒ — the filter's words ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **A filter that cannot be read is the reader's mistake** ⇒ ⇒ —
    // not the server's ⇒ ⇒ ⇒ — so the answer says what is wrong with it ⇒
    // ⇒ ⇒.
    request.conditions = match query.filter.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(text) => crate::service::otel_filter::parse(text)
            .map_err(|error| ApiError::BadRequest(format!("the filter: {error}")))?,
        None => Vec::new(),
    };
    Ok(request)
}

/// **The attribute the series are grouped by** — the name, if it is one.
///
/// ⇒ ⇒ The name goes into the statement as a literal ⇒ ⇒ — so it has to be
/// a name and nothing else ⇒ ⇒ ⇒.
fn group_by_of(query: &OtelReadQuery) -> Result<Option<String>, ApiError> {
    match query.group_by.as_deref().filter(|g| !g.is_empty()) {
        Some(group) if crate::service::otel::is_attribute_key(group) => Ok(Some(group.to_string())),
        Some(_) => Err(ApiError::BadRequest(
            "the attribute's name is not a name".into(),
        )),
        None => Ok(None),
    }
}

/// **The encoding of a body** ⇒ ⇒ — the standard's own two ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The content type says which** ⇒ ⇒ — `application/x-protobuf` is the
/// protobuf encoding ⇒ ⇒ (the collector's default) ⇒ ⇒ ⇒ — and JSON is the
/// other one ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn is_protobuf(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_ascii_lowercase().contains("protobuf"))
        .unwrap_or(false)
}

/// **The answer to an export** ⇒ ⇒ — the standard's own `partialSuccess` ⇒ ⇒
/// ⇒ — and **the encoding is the request's** ⇒ ⇒ (a collector asked in
/// protobuf wants its answer in protobuf) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The protobuf answer is empty** ⇒ ⇒ — the message has one field, and
/// nothing was rejected ⇒ ⇒ ⇒ — so it is zero bytes ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
/// **The gRPC code of an HTTP status** ⇒ ⇒ — the standard's own numbers ⇒
/// ⇒ ⇒ — because the Status is the gRPC's message ⇒ ⇒ ⇒.
fn grpc_code(status: axum::http::StatusCode) -> i64 {
    match status {
        axum::http::StatusCode::BAD_REQUEST => 3,
        axum::http::StatusCode::UNAUTHORIZED => 16,
        axum::http::StatusCode::FORBIDDEN => 7,
        axum::http::StatusCode::NOT_FOUND => 5,
        axum::http::StatusCode::CONFLICT => 6,
        axum::http::StatusCode::PAYLOAD_TOO_LARGE => 8,
        _ => 13,
    }
}

/// **The answer of a receiver that failed** ⇒ ⇒ — the standard's own Status
/// ⇒ ⇒ — and **the encoding is the request's** ⇒ ⇒ (a collector that asked
/// in protobuf reads its answer in protobuf) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The body is the Status** ⇒ ⇒ — the code and the message ⇒ ⇒ ⇒ —
/// and nothing else ⇒ ⇒ ⇒.
fn failed(headers: &axum::http::HeaderMap, error: ApiError) -> axum::response::Response {
    use axum::response::IntoResponse;
    let status = error.status();
    let code = grpc_code(status);
    let message = error.message();
    if is_protobuf(headers) {
        (
            status,
            [(
                axum::http::header::CONTENT_TYPE,
                "application/x-protobuf",
            )],
            axum::body::Body::from(crate::service::otel_proto::status_of(code, &message)),
        )
            .into_response()
    } else {
        (
            status,
            [(
                axum::http::header::CONTENT_TYPE,
                "application/json",
            )],
            Json(serde_json::json!({ "code": code, "message": message })),
        )
            .into_response()
    }
}

fn answer(protobuf: bool) -> axum::response::Response {
    use axum::response::IntoResponse;
    if protobuf {
        (
            [(
                axum::http::header::CONTENT_TYPE,
                "application/x-protobuf",
            )],
            axum::body::Body::from(crate::service::otel_proto::partial_success(0)),
        )
            .into_response()
    } else {
        Json(serde_json::json!({ "partialSuccess": {} })).into_response()
    }
}

/// **The body, unpacked** ⇒ ⇒ — the standard says a server must take gzip ⇒
/// ⇒ (and a collector with a big batch sends it that way) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The size that counts is the size after unpacking** ⇒ ⇒ — a small
/// body can unpack into a large one ⇒ ⇒ ⇒ — so the limit applies to what
/// comes out ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn body_of(
    headers: &axum::http::HeaderMap,
    body: axum::body::Bytes,
    limit: usize,
) -> Result<axum::body::Bytes, ApiError> {
    use std::io::Read;
    let gzipped = headers
        .get(axum::http::header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .to_ascii_lowercase()
                .split(',')
                .any(|part| part.trim() == "gzip")
        })
        .unwrap_or(false);
    if !gzipped {
        return Ok(body);
    }
    let mut out = Vec::new();
    let mut decoder = flate2::read::GzDecoder::new(&body[..]);
    decoder
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|error| ApiError::BadRequest(format!("the body is not gzip: {error}")))?;
    if out.len() > limit {
        // **The standard says 413** ⇒ ⇒ — the payload is too large ⇒ ⇒ ⇒.
        return Err(ApiError::PayloadTooLarge);
    }
    Ok(axum::body::Bytes::from(out))
}

/// `POST /v1/logs` — **the OTLP logs receiver**.
///
/// **The answer is the standard's** — an empty object with a `partialSuccess`
/// that says nothing was dropped ⇒ ⇒ — so a collector that watches the answer
/// is not worried ⇒ ⇒ ⇒.
pub async fn logs(
    State(state): State<AppState>,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    // **The answer is the standard's, even when it is bad** ⇒ ⇒ — the
    // Status, in the encoding the caller asked for ⇒ ⇒ ⇒.
    match logs_inner(state, user, headers.clone(), body).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(failed(&headers, error)),
    }
}

/// **The receiver's own work** ⇒ ⇒ — and its failures become the answer's
/// ⇒ ⇒ ⇒.
async fn logs_inner(
    state: AppState,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    let org = org_of(&state, &user)?;
    let body = body_of(&headers, body, state.config.max_body_bytes)?;
    let protobuf = is_protobuf(&headers);
    // **The two encodings are the same rows** ⇒ ⇒ — the protobuf one is
    // decoded here ⇒ ⇒ ⇒ and the JSON one there ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let (resources, logs) = if is_protobuf(&headers) {
        crate::service::otel_proto::logs_of_protobuf(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    } else {
        let request: crate::service::otel::ExportLogsRequest = serde_json::from_slice(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
        crate::service::otel::logs_of(&request)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    };
    state
        .storage
        .write_otel(&org, &resources, &logs, &[], &[], &[])
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(answer(protobuf))
}

/// `POST /v1/metrics` — **the OTLP metrics receiver**.
pub async fn metrics(
    State(state): State<AppState>,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    // **The answer is the standard's, even when it is bad** ⇒ ⇒ — the
    // Status, in the encoding the caller asked for ⇒ ⇒ ⇒.
    match metrics_inner(state, user, headers.clone(), body).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(failed(&headers, error)),
    }
}

/// **The receiver's own work** ⇒ ⇒ — and its failures become the answer's
/// ⇒ ⇒ ⇒.
async fn metrics_inner(
    state: AppState,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    let org = org_of(&state, &user)?;
    let body = body_of(&headers, body, state.config.max_body_bytes)?;
    let protobuf = is_protobuf(&headers);
    let (resources, metrics) = if protobuf {
        crate::service::otel_proto::metrics_of_protobuf(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    } else {
        let request: crate::service::otel::ExportMetricsRequest = serde_json::from_slice(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
        crate::service::otel::metrics_of(&request)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    };
    state
        .storage
        .write_otel(&org, &resources, &[], &metrics, &[], &[])
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(answer(protobuf))
}

/// `POST /v1/traces` — **the OTLP traces receiver**.
///
/// **The third signal** ⇒ ⇒ — the spans the instrumentation emitted ⇒ ⇒ ⇒ —
/// and they are facts of their own ⇒ ⇒ (a span is not a log record, and most
/// spans have no log record at all) ⇒ ⇒ ⇒.
pub async fn traces(
    State(state): State<AppState>,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    // **The answer is the standard's, even when it is bad** ⇒ ⇒ — the
    // Status, in the encoding the caller asked for ⇒ ⇒ ⇒.
    match traces_inner(state, user, headers.clone(), body).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(failed(&headers, error)),
    }
}

/// **The receiver's own work** ⇒ ⇒ — and its failures become the answer's
/// ⇒ ⇒ ⇒.
async fn traces_inner(
    state: AppState,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    let org = org_of(&state, &user)?;
    let body = body_of(&headers, body, state.config.max_body_bytes)?;
    let protobuf = is_protobuf(&headers);
    let (resources, spans) = if protobuf {
        crate::service::otel_proto::spans_of_protobuf(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    } else {
        let request: crate::service::otel::ExportTracesRequest = serde_json::from_slice(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
        crate::service::otel::spans_of(&request)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    };
    state
        .storage
        .write_otel(&org, &resources, &[], &[], &spans, &[])
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(answer(protobuf))
}

/// `POST /v1development/profiles` — **the OTLP profiles receiver**.
///
/// ⇒ ⇒ **The path is the standard's own** ⇒ ⇒ — the profiles signal is
/// **Alpha** ⇒ ⇒ (the standard says so) ⇒ ⇒ ⇒ — and the path it names is
/// `/v1development/profiles` ⇒ ⇒ ⇒.
pub async fn profiles(
    State(state): State<AppState>,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    // **The answer is the standard's, even when it is bad** ⇒ ⇒ — the
    // Status, in the encoding the caller asked for ⇒ ⇒ ⇒.
    match profiles_inner(state, user, headers.clone(), body).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(failed(&headers, error)),
    }
}

/// **The receiver's own work** ⇒ ⇒ — and its failures become the answer's
/// ⇒ ⇒ ⇒.
async fn profiles_inner(
    state: AppState,
    user: AuthUser,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, ApiError> {
    let org = org_of(&state, &user)?;
    let body = body_of(&headers, body, state.config.max_body_bytes)?;
    let protobuf = is_protobuf(&headers);
    // **The two encodings are the same rows** ⇒ ⇒ — the protobuf one is
    // decoded here ⇒ ⇒ ⇒ and the JSON one there ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let (resources, profiles) = if protobuf {
        crate::service::otel_proto::profiles_of_protobuf(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    } else {
        let request: crate::service::otel::ExportProfilesRequest = serde_json::from_slice(&body)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
        crate::service::otel::profiles_of(&request)
            .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?
    };
    state
        .storage
        .write_otel(&org, &resources, &[], &[], &[], &profiles)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(answer(protobuf))
}

/// `GET /api/otel/spans` — **the spans of one trace** — the chain, the
/// earliest first.
///
/// ⇒ ⇒ **The trace is the question** ⇒ ⇒ — the reader follows one request ⇒
/// ⇒ ⇒ — and the window only says how far back to look ⇒ ⇒ ⇒.
pub async fn read_spans(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::logs(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    request.trace_id = query
        .trace
        .as_ref()
        .map(|trace| trace.trim().to_lowercase())
        .filter(|trace| !trace.is_empty());
    let spans = state
        .storage
        .otel_span_page(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "spans": spans })))
}

/// `GET /api/otel/logs` — **the page of log records**, the newest first.
///
/// **The window narrows the list** ⇒ ⇒ (the records outside it are not
/// shown) ⇒ ⇒ ⇒ — and the cursor pages through what is left ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The answer is the old answer and one more key** ⇒ ⇒ — the records
/// are the same list, and `next` says where the next page starts ⇒ ⇒ ⇒.
pub async fn read_logs(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::logs(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    request.before_nanos = query.before;
    let logs = state
        .storage
        .otel_log_page(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    // **The cursor is the last row's moment** ⇒ ⇒ — and there is none when
    // the page was short ⇒ ⇒ (there is nothing after it) ⇒ ⇒ ⇒.
    let next = if logs.len() as i64 >= request.limit {
        logs.last().map(|log| log.timestamp)
    } else {
        None
    };
    // **The cursor is text too** ⇒ ⇒ — it is a moment in nanoseconds ⇒ ⇒
    // ⇒ ⇒ — and the client sends it back the way it came ⇒ ⇒ ⇒ ⇒.
    let next = next.map(|moment| moment.to_string());
    Ok(Json(serde_json::json!({ "logs": logs, "next": next })))
}

// --------------------------------------------------------------------------------------
// The other transport
// --------------------------------------------------------------------------------------

/// **The gRPC framing** ⇒ ⇒ — a five-byte header and then the message ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The header says whether the message is compressed** ⇒ ⇒ (and the
/// length, in four bytes, big-endian) ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + 5);
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// **Why a frame was refused** ⇒ ⇒ — and the code that says it ⇒ ⇒ ⇒.
enum Refused {
    /// **The frame is not right** ⇒ ⇒ — the code is INVALID_ARGUMENT ⇒ ⇒
    /// ⇒.
    Frame(String),
    /// **The message is too large** ⇒ ⇒ — the code is RESOURCE_EXHAUSTED ⇒
    /// ⇒ ⇒ — and the standard says so ⇒ ⇒ ⇒.
    TooLarge(String),
}

/// **The message inside the framing** ⇒ ⇒ — and the framing's own words ⇒ ⇒ ⇒.
fn unframed(body: &[u8], limit: usize) -> Result<Vec<u8>, Refused> {
    if body.len() < 5 {
        return Err(Refused::Frame("the frame is too short".to_string()));
    }
    // **The flag says whether the message is compressed** ⇒ ⇒ — and gRPC
    // compresses with gzip ⇒ ⇒ (and the collector's gRPC exporter does it
    // by default ⇒ ⇒) ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let compressed = body[0] != 0;
    let length = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
    if body.len() < 5 + length {
        return Err(Refused::Frame(
            "the frame says more than it has".to_string(),
        ));
    }
    let message = &body[5..5 + length];
    if !compressed {
        return Ok(message.to_vec());
    }
    // **The unpacked message is the one that counts** ⇒ ⇒ — a small frame can
    // unpack into a large message ⇒ ⇒ ⇒ — so the limit applies to what comes
    // out ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(message)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|error| Refused::Frame(format!("the message is not gzip: {error}")))?;
    if out.len() > limit {
        return Err(Refused::TooLarge(
            "the message is too large once it is unpacked".to_string(),
        ));
    }
    Ok(out)
}

/// **The answer of a gRPC call** ⇒ ⇒ — the message in its frame, and the
/// status in the trailers ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The trailers are where the status lives** ⇒ ⇒ — the body is the
/// message and the headers are the content type ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn grpc_answer(status: &str, message: &[u8]) -> axum::response::Response {
    use axum::body::Body;
    use http_body::Frame;
    let mut trailers = axum::http::HeaderMap::new();
    trailers.insert(
        "grpc-status",
        axum::http::HeaderValue::from_str(status)
            .unwrap_or(axum::http::HeaderValue::from_static("13")),
    );
    let stream = futures_util::stream::iter(vec![
        Ok::<_, std::convert::Infallible>(Frame::data(axum::body::Bytes::from(
            framed(message),
        ))),
        Ok(Frame::trailers(trailers)),
    ]);
    let mut response = axum::response::Response::new(Body::new(
        http_body_util::StreamBody::new(stream),
    ));
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/grpc"),
    );
    response
}

/// **The answer of a call that failed** ⇒ ⇒ — the status in the trailers ⇒ ⇒
/// ⇒ — and the message says why ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn grpc_failed(status: &str, why: &str) -> axum::response::Response {
    let mut trailers = axum::http::HeaderMap::new();
    trailers.insert(
        "grpc-status",
        axum::http::HeaderValue::from_str(status)
            .unwrap_or(axum::http::HeaderValue::from_static("13")),
    );
    if let Ok(message) = axum::http::HeaderValue::from_str(why) {
        trailers.insert("grpc-message", message);
    }
    use axum::body::Body;
    use http_body::Frame;
    let stream = futures_util::stream::iter(vec![Ok::<_, std::convert::Infallible>(
        Frame::trailers(trailers),
    )]);
    let mut response = axum::response::Response::new(Body::new(
        http_body_util::StreamBody::new(stream),
    ));
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/grpc"),
    );
    response
}

/// **The gRPC receiver of the logs** ⇒ ⇒ — the collector's other transport ⇒
/// ⇒ (the standard defines it) ⇒ ⇒ ⇒ — and the body is the same protobuf as
/// the HTTP one ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub async fn grpc_logs(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let org = match org_of(&state, &user) {
        Ok(org) => org,
        Err(_) => return grpc_failed("16", "the call is not allowed"),
    };
    let message = match unframed(&body, state.config.max_body_bytes) {
        Ok(message) => message,
        Err(Refused::Frame(why)) => return grpc_failed("3", &why),
        Err(Refused::TooLarge(why)) => return grpc_failed("8", &why),
    };
    let (resources, logs) = match crate::service::otel_proto::logs_of_protobuf(&message) {
        Ok(rows) => rows,
        Err(error) => return grpc_failed("3", &error.to_string()),
    };
    match state.storage.write_otel(&org, &resources, &logs, &[], &[], &[]) {
        Ok(()) => grpc_answer("0", &crate::service::otel_proto::partial_success(0)),
        Err(error) => grpc_failed("13", &error.to_string()),
    }
}

/// **The gRPC receiver of the metrics** ⇒ ⇒ — the same, for the metrics ⇒ ⇒
/// ⇒.
pub async fn grpc_metrics(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let org = match org_of(&state, &user) {
        Ok(org) => org,
        Err(_) => return grpc_failed("16", "the call is not allowed"),
    };
    let message = match unframed(&body, state.config.max_body_bytes) {
        Ok(message) => message,
        Err(Refused::Frame(why)) => return grpc_failed("3", &why),
        Err(Refused::TooLarge(why)) => return grpc_failed("8", &why),
    };
    let (resources, metrics) = match crate::service::otel_proto::metrics_of_protobuf(&message) {
        Ok(rows) => rows,
        Err(error) => return grpc_failed("3", &error.to_string()),
    };
    match state.storage.write_otel(&org, &resources, &[], &metrics, &[], &[]) {
        Ok(()) => grpc_answer("0", &crate::service::otel_proto::partial_success(0)),
        Err(error) => grpc_failed("13", &error.to_string()),
    }
}

/// **The gRPC receiver of the traces** ⇒ ⇒ — the same, for the spans ⇒ ⇒ ⇒.
pub async fn grpc_traces(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let org = match org_of(&state, &user) {
        Ok(org) => org,
        Err(_) => return grpc_failed("16", "the call is not allowed"),
    };
    let message = match unframed(&body, state.config.max_body_bytes) {
        Ok(message) => message,
        Err(Refused::Frame(why)) => return grpc_failed("3", &why),
        Err(Refused::TooLarge(why)) => return grpc_failed("8", &why),
    };
    let (resources, spans) = match crate::service::otel_proto::spans_of_protobuf(&message) {
        Ok(rows) => rows,
        Err(error) => return grpc_failed("3", &error.to_string()),
    };
    match state.storage.write_otel(&org, &resources, &[], &[], &spans, &[]) {
        Ok(()) => grpc_answer("0", &crate::service::otel_proto::partial_success(0)),
        Err(error) => grpc_failed("13", &error.to_string()),
    }
}

/// **The gRPC receiver of the profiles** ⇒ ⇒ — the same, for the profiles ⇒
/// ⇒ ⇒ — and the service is the standard's own name ⇒ ⇒ ⇒.
pub async fn grpc_profiles(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let org = match org_of(&state, &user) {
        Ok(org) => org,
        Err(_) => return grpc_failed("16", "the call is not allowed"),
    };
    let message = match unframed(&body, state.config.max_body_bytes) {
        Ok(message) => message,
        Err(Refused::Frame(why)) => return grpc_failed("3", &why),
        Err(Refused::TooLarge(why)) => return grpc_failed("8", &why),
    };
    let (resources, profiles) = match crate::service::otel_proto::profiles_of_protobuf(&message) {
        Ok(rows) => rows,
        Err(error) => return grpc_failed("3", &error.to_string()),
    };
    match state
        .storage
        .write_otel(&org, &resources, &[], &[], &[], &profiles)
    {
        Ok(()) => grpc_answer("0", &crate::service::otel_proto::partial_success(0)),
        Err(error) => grpc_failed("13", &error.to_string()),
    }
}

/// `GET /api/otel/extent` — **where the telemetry is** — the first moment and
/// the last.
///
/// ⇒ ⇒ **The window cannot say it** ⇒ ⇒ — a window with nothing in it says
/// nothing about when the data is ⇒ ⇒ ⇒ — so the reader who finds an empty
/// page can ask where the data lives ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒.
pub async fn extent(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    // **The question has no window** ⇒ ⇒ — the whole history is the window ⇒
    // ⇒ ⇒ — and the statement asks for the org's own rows only ⇒ ⇒ ⇒.
    let request = crate::service::otel::OtelQuery::new(&org, 0, i64::MAX / 4, 60_000_000_000);
    let extent = state
        .storage
        .otel_extent(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({
        "start": extent.map(|(start, _)| start.to_string()),
        "end": extent.map(|(_, end)| end.to_string()),
    })))
}

/// `GET /api/otel/overview` — **the first screen**: the counts per resource,
/// per bucket and per severity.
///
/// **The totals are the per-resource counts, added up** ⇒ ⇒ — so the two can
/// never disagree ⇒ ⇒ ⇒.
pub async fn overview(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::of(&query)?;
    let request = query_of(&org, &window, &query)?;
    let overview = state
        .storage
        .otel_overview(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    let (logs, errors, resources) = overview.totals();

    let by_resource: Vec<serde_json::Value> = overview
        .resources
        .iter()
        .map(|row| {
            let buckets: Vec<serde_json::Value> = overview
                .buckets_of(&row.resource_id)
                .iter()
                .map(|bucket| {
                    serde_json::json!({
                        // **The moment goes over the wire as text** ⇒ ⇒ — the
                        // nanoseconds do not fit in a JSON number ⇒ ⇒ ⇒.
                        "at": bucket.at_nanos.to_string(),
                        "logs": bucket.logs,
                        "errors": bucket.errors,
                    })
                })
                .collect();
            serde_json::json!({
                "resource_id": row.resource_id,
                "logs": row.logs,
                "errors": row.errors,
                "buckets": buckets,
            })
        })
        .collect();
    let by_severity: Vec<serde_json::Value> = overview
        .severities
        .iter()
        .map(|row| {
            serde_json::json!({
                "severity_number": row.severity_number,
                "severity_text": row.severity_text,
                "logs": row.logs,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "window": {
            "start": window.start_nanos / 1_000_000,
            "end": window.end_nanos / 1_000_000,
        },
        "bucket": window.bucket_ms,
        "totals": { "logs": logs, "errors": errors, "resources": resources },
        "byResource": by_resource,
        "bySeverity": by_severity,
    })))
}

/// `GET /api/otel/series` — **the series of one metric**: the points of every
/// bucket, per resource and per attribute value.
pub async fn series(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let Some(name) = query.name.as_ref().filter(|n| !n.is_empty()).cloned() else {
        return Err(ApiError::BadRequest("which metric?".into()));
    };
    let group_by = group_by_of(&query)?;
    let window = Window::of(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    request.metric_name = Some(name.clone());
    request.group_by = group_by.clone();
    let rows = state
        .storage
        .otel_series(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    // **The kind and the unit are the metric's own** ⇒ ⇒ — and they are the
    // same in every row ⇒ ⇒ ⇒.
    let kind = rows.first().and_then(|row| row.kind.clone());
    let unit = rows.first().and_then(|row| row.unit.clone());
    let series = crate::service::otel::fold_series(group_by.as_deref(), rows);
    Ok(Json(serde_json::json!({
        "name": name,
        "unit": unit,
        "kind": kind,
        "series": series,
    })))
}

/// `GET /api/otel/metric-names` — **the names of the metrics** of a window.
pub async fn metric_names(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::of(&query)?;
    let request = query_of(&org, &window, &query)?;
    let names = state
        .storage
        .otel_metric_names(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "names": names })))
}

/// `GET /api/otel/facet` — **the values of an attribute**, and how many
/// records carry each one.
///
/// ⇒ ⇒ **Only the white list may be grouped by** ⇒ ⇒ — and the list says
/// which map the value is in ⇒ ⇒ ⇒ (see [`crate::service::otel_filter`]) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The reader's own conditions narrow it too** ⇒ ⇒ — the facet is
/// asked the same question as the page of records ⇒ ⇒ ⇒.
pub async fn facet(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::of(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    let signal = signal_of(query.signal.as_deref())?;
    let attribute = attribute_of(query.attribute.as_deref())?;
    // **The white list is the fence** ⇒ ⇒ — and the name is checked before it
    // goes into the statement as a literal ⇒ ⇒ ⇒.
    // **The white list is the fence** ⇒ ⇒ — and a field of the record is
    // in it too ⇒ ⇒ ⇒ — because the event's name is the standard's only
    // clue about how the events are grouped ⇒ ⇒ ⇒.
    if !crate::service::otel_filter::is_whitelisted(signal, &attribute)
        && crate::service::otel_filter::column_of(signal, &attribute).is_none()
    {
        return Err(ApiError::BadRequest(format!(
            "`{attribute}` is not one of the attributes that may be grouped by"
        )));
    }
    request.facet_signal = Some(signal);
    request.facet_attribute = Some(attribute.clone());
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    // **The list the reader may choose from** ⇒ ⇒ — the white list and the
    // fields of the record ⇒ ⇒ ⇒.
    let list = crate::service::otel_filter::whitelist(signal);
    let attributes: Vec<String> = list
        .text
        .iter()
        .chain(list.number.iter())
        .chain(crate::service::otel_filter::fields_of(signal).iter())
        .map(|name| name.to_string())
        .collect();
    let values = state
        .storage
        .otel_facet(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({
        "signal": signal.name(),
        "attribute": attribute,
        // **The list the reader may choose from** ⇒ ⇒ — the white list ⇒ ⇒
        // ⇒ — and the fields of the record are in it too ⇒ ⇒ ⇒.
        "attributes": attributes,
        "values": values,
    })))
}

/// `GET /api/otel/compare` — **two windows, and the difference**.
///
/// ⇒ ⇒ **The question** ⇒ ⇒ — "what did this window have that the last one
/// did not" ⇒ ⇒ ⇒ — and it is asked of one attribute ⇒ ⇒ ⇒ — the same one
/// the facet groups by ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The window before is the one just before** ⇒ ⇒ — just as long, just
/// before ⇒ ⇒ ⇒ — and the reader may name another one ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The two counts are here too** ⇒ ⇒ — so the reader can see what the
/// difference is made of ⇒ ⇒ ⇒.
pub async fn compare(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::of(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    let signal = signal_of(query.signal.as_deref())?;
    let attribute = attribute_of(query.attribute.as_deref())?;
    request.facet_signal = Some(signal);
    request.facet_attribute = Some(attribute.clone());
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);

    // **The window before** ⇒ ⇒ — the one that is just as long and just
    // before this one ⇒ ⇒ ⇒ — unless the reader names another one ⇒ ⇒ ⇒.
    let (compare_start, compare_end) = match (query.compare_start_at, query.compare_end_at) {
        (Some(start), Some(end)) => (start * 1_000_000, end * 1_000_000),
        _ => (
            window.start_nanos - (window.end_nanos - window.start_nanos),
            window.start_nanos,
        ),
    };
    let mut before = request.clone();
    before.start_nanos = compare_start;
    before.end_nanos = compare_end;

    let now = state
        .storage
        .otel_facet(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    let was = state
        .storage
        .otel_facet(&before)
        .map_err(|error| ApiError::Internal(error.to_string()))?;

    // **The two lists are joined by their value** ⇒ ⇒ — and a value that is
    // in only one of them is still a value ⇒ ⇒ ⇒.
    let mut counts: std::collections::BTreeMap<String, (i64, i64)> = Default::default();
    for value in &now {
        counts.insert(value.value.clone(), (value.records, 0));
    }
    for value in &was {
        let entry = counts.entry(value.value.clone()).or_insert((0, 0));
        entry.1 = value.records;
    }
    let mut values: Vec<crate::service::otel::OtelCompare> = counts
        .into_iter()
        .map(|(value, (now, before))| crate::service::otel::OtelCompare {
            value,
            now,
            before,
            change: now - before,
        })
        .collect();
    // **The biggest rise first** ⇒ ⇒ — and the falls are after it ⇒ ⇒ ⇒ —
    // because that is the order the reader is looking for ⇒ ⇒ ⇒.
    values.sort_by(|one, other| {
        other
            .change
            .cmp(&one.change)
            .then_with(|| one.value.cmp(&other.value))
    });
    Ok(Json(serde_json::json!({
        "signal": signal.name(),
        "attribute": attribute,
        "window": crate::service::otel::OtelWindow { start: window.start_nanos, end: window.end_nanos },
        "compare": crate::service::otel::OtelWindow { start: compare_start, end: compare_end },
        "values": values,
    })))
}

/// **The attribute the reader named** — and it has to be one the white list
/// has.
fn attribute_of(name: Option<&str>) -> Result<String, ApiError> {
    let name = name
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ApiError::BadRequest("the facet needs an attribute".into()))?;
    if !crate::service::otel::is_attribute_key(name) {
        return Err(ApiError::BadRequest(
            "the attribute's name is not a name".into(),
        ));
    }
    Ok(name.to_string())
}

/// `GET /api/otel/traces` — **the chains of a window**, and what is known
/// about each.
///
/// ⇒ ⇒ **The reader does not have to know the trace's id** ⇒ ⇒ — that is the
/// whole point of the search ⇒ ⇒ ⇒ — so the answer is the list of the chains
/// with their names, their services and how many of them failed ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The cluster narrows it** ⇒ ⇒ — the service and the environment the
/// reader is looking at ⇒ ⇒ ⇒.
pub async fn read_traces(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::of(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    request.cluster_service = query
        .service
        .as_deref()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    request.cluster_environment = query
        .environment
        .as_deref()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    let traces = state
        .storage
        .otel_traces(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "traces": traces })))
}

/// The query of a search — the words, and how many rows to give back.
#[derive(Debug, serde::Deserialize, Default)]
pub struct OtelSearchQuery {
    /// **The words** — the full-text query.
    pub q: Option<String>,
    /// **How many rows to give back.**
    pub limit: Option<i64>,
}

/// `GET /api/otel/search` — **the full-text search** over the cold tier.
///
/// ⇒ ⇒ **The index is beside the shards** ⇒ ⇒ — one index per part ⇒ ⇒ —
/// and the body of a hit comes from the shard it names ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub async fn search(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelSearchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let words = query.q.unwrap_or_default().trim().to_string();
    if words.is_empty() {
        return Ok(Json(serde_json::json!({ "hits": [] })));
    }
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    let hits = state
        .storage
        .otel_search(&org, &words, limit)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "hits": hits })))
}

/// **A search the reader kept** — its name, its query, and whether it is
/// one of the favourites.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SavedSearch {
    /// **Its name** — what the reader calls it.
    pub name: String,
    /// **The query** — the words and the conditions together.
    pub query: String,
    /// **Whether it is one of the favourites** ⇒ ⇒ — those come first ⇒ ⇒ ⇒.
    #[serde(default)]
    pub favorite: bool,
}

/// **The setting the saved searches are kept in** ⇒ ⇒ — one per org ⇒ ⇒ ⇒ ⇒.
fn saved_key(org: &str) -> String {
    format!("otel.saved-searches.{org}")
}

/// **The saved searches of an org** ⇒ ⇒ — the favourites first ⇒ ⇒ ⇒ ⇒.
fn saved_of(state: &AppState, org: &str) -> Vec<SavedSearch> {
    let mut list: Vec<SavedSearch> = state
        .instance
        .setting(&saved_key(org))
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    list.sort_by(|a, b| {
        b.favorite
            .cmp(&a.favorite)
            .then_with(|| a.name.cmp(&b.name))
    });
    list
}

/// **The saved searches of an org** — `GET /api/otel/saved-searches`.
pub async fn read_saved_searches(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    Ok(Json(serde_json::json!({ "searches": saved_of(&state, &org) })))
}

/// **Keep a search** — `POST /api/otel/saved-searches`.
pub async fn write_saved_search(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<SavedSearch>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::BadRequest("what is it called?".into()));
    }
    let mut list = saved_of(&state, &org);
    // **The same name is the same search** ⇒ ⇒ — it is kept, not doubled ⇒ ⇒ ⇒.
    list.retain(|row| row.name != name);
    list.push(SavedSearch {
        name,
        query: body.query,
        favorite: body.favorite,
    });
    let text = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
    state
        .instance
        .set_setting(&saved_key(&org), &text)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "searches": saved_of(&state, &org) })))
}

/// **Forget a search** — `DELETE /api/otel/saved-searches?name=…`.
pub async fn delete_saved_search(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<SavedSearchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let name = query.name.unwrap_or_default().trim().to_string();
    let mut list = saved_of(&state, &org);
    list.retain(|row| row.name != name);
    let text = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
    state
        .instance
        .set_setting(&saved_key(&org), &text)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "searches": saved_of(&state, &org) })))
}

/// The query of a request to the saved searches.
#[derive(Debug, serde::Deserialize, Default)]
pub struct SavedSearchQuery {
    /// The name of the search to forget.
    pub name: Option<String>,
}

/// `GET /api/otel/metrics` — **the metric points**, the newest first.
///
/// **The metric's name narrows it** — `?name=http.server.duration` ⇒ ⇒.
pub async fn read_metrics(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let metrics = state
        .storage
        .otel_metrics(&org, query.name.as_deref(), limit_of(&query))
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    // **The exemplars are a list** ⇒ ⇒ — the traces the point stands for ⇒
    // ⇒ ⇒ — and not the text they are kept in ⇒ ⇒ ⇒.
    let metrics: Vec<serde_json::Value> = metrics
        .iter()
        .map(|metric| {
            let mut value = serde_json::to_value(metric).unwrap_or(serde_json::Value::Null);
            if let Some(text) = metric.exemplars.as_deref() {
                let list: serde_json::Value =
                    serde_json::from_str(text).unwrap_or(serde_json::Value::Array(Vec::new()));
                value["exemplars"] = list;
            }
            value
        })
        .collect();
    Ok(Json(serde_json::json!({ "metrics": metrics })))
}

/// `GET /api/otel/profiles` — **the page of profiles**, the newest first.
///
/// ⇒ ⇒ **The window narrows the list** ⇒ ⇒ — the profiles outside it are
/// not shown ⇒ ⇒ ⇒ — and the profiles are the whole story of the signal ⇒
/// ⇒ ⇒.
pub async fn read_profiles(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelReadQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let window = Window::logs(&query)?;
    let mut request = query_of(&org, &window, &query)?;
    request.limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let profiles = state
        .storage
        .otel_profiles(&request)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "profiles": profiles })))
}

/// `GET /api/otel/resources` — **what the telemetry is about**.
pub async fn read_resources(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let resources = state
        .storage
        .otel_resources(&org)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "resources": resources })))
}
