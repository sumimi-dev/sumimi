//! The telemetry's endpoints — **the OTLP receivers and the reads**.
//!
//! **The receivers are OTLP's own addresses** — `/v1/logs` and `/v1/metrics`
//! ⇒ ⇒ — so an OpenTelemetry Collector (or any agent that speaks OTLP) can
//! point at this instance without knowing anything about it ⇒ ⇒ ⇒.
//!
//! **The payload is the OTLP/HTTP JSON encoding** ⇒ ⇒ — the standard's own
//! JSON form of the protobuf ⇒ ⇒ — so nothing has to be compiled in to read
//! it ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The names and the terms are OTel's** ⇒ ⇒ — the resource attributes,
//! the metric kinds, the log record's fields ⇒ ⇒ — and the rows land in the
//! tables of [`crate::schema`] ⇒ ⇒ ⇒.

use axum::extract::{Query, State};
use axum::Json;

use crate::api::AppState;
use crate::auth::AuthUser;
use crate::error::ApiError;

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

/// `POST /v1/logs` — **the OTLP logs receiver**.
///
/// **The answer is the standard's** — an empty object with a `partialSuccess`
/// that says nothing was dropped ⇒ ⇒ — so a collector that watches the answer
/// is not worried ⇒ ⇒ ⇒.
pub async fn logs(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let request: crate::otel::ExportLogsRequest = serde_json::from_slice(&body)
        .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
    let (resources, logs) = crate::otel::logs_of(&request)
        .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?;
    state
        .storage
        .write_otel(&org, &resources, &logs, &[])
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "partialSuccess": {} })))
}

/// `POST /v1/metrics` — **the OTLP metrics receiver**.
pub async fn metrics(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let request: crate::otel::ExportMetricsRequest = serde_json::from_slice(&body)
        .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not JSON: {error}")))?;
    let (resources, metrics) = crate::otel::metrics_of(&request)
        .map_err(|error| ApiError::BadRequest(format!("the OTLP payload is not right: {error}")))?;
    state
        .storage
        .write_otel(&org, &resources, &[], &metrics)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "partialSuccess": {} })))
}

/// `GET /api/otel/logs` — **the log records**, the newest first.
pub async fn read_logs(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<OtelQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = org_of(&state, &user)?;
    let logs = state
        .storage
        .otel_logs(&org, limit_of(&query))
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(serde_json::json!({ "logs": logs })))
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
    Ok(Json(serde_json::json!({ "metrics": metrics })))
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
