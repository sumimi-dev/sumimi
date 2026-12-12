//! The instance's own health — the self-check.
//!
//! **What is wrong with the box**, in one answer: the room left on the disk
//! the data is on, the memory the process is holding against the budget, how
//! busy the machine is, and what the writer is doing.
//!
//! The numbers come from the samples the instance takes once a minute (see
//! [`crate::status`]), so the screen shows what happened and not only what
//! is.

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::AppState;
use crate::models::Warning;

/// How many minutes of samples to answer.
#[derive(Debug, Deserialize)]
pub struct SamplesQuery {
    #[serde(default)]
    pub minutes: Option<i64>,
}

/// `GET /api/status` — the instance's own health, and what is wrong with it.
pub async fn status(State(state): State<AppState>) -> Json<Value> {
    let sample = state.instance.last_sample().unwrap_or(None);
    let machine = crate::machine::machine();

    let disk_free = sample.as_ref().and_then(|s| s.disk_free);
    let disk_total = sample.as_ref().and_then(|s| s.disk_total);
    let rss = crate::rss::current_rss_portable();
    let limit = machine.ram_limit_bytes.or(machine.ram_bytes);

    let warnings = warnings(&state, disk_free, disk_total, rss, limit);

    Json(json!({
        "ok": warnings.is_empty(),
        "disk": {
            "free": disk_free,
            "total": disk_total,
            "percent": percent(disk_free, disk_total),
        },
        "memory": {
            "rss": rss,
            "peak": crate::rss::peak_rss(),
            "limit": limit,
            "percent": percent(rss, limit),
        },
        "load": {
            "one": sample.as_ref().and_then(|s| s.load),
            "cores": machine.cores,
        },
        "writer": {
            "queued": state.writer.queued(),
            "dropped": state.writer.dropped(),
            "flushes": state.writer.flushes(),
            "p99Ms": state.writer.flush_percentile(99),
        },
        "websites": state.storage.stats().map(|s| s.websites).unwrap_or(0),
        "sample": sample,
        "warnings": warnings,
        "thresholds": {
            "diskPercent": state.config.warn_disk_percent,
            "memoryPercent": state.config.warn_memory_percent,
        },
    }))
}

/// `GET /api/status/samples` — the samples of the last minutes.
///
/// **The default is the last two hours** — long enough to see a pattern,
/// short enough to read.
pub async fn samples(
    State(state): State<AppState>,
    Query(query): Query<SamplesQuery>,
) -> Json<Value> {
    let minutes = query.minutes.unwrap_or(120).clamp(1, 7 * 24 * 60);
    let since = chrono::Utc::now().timestamp() - minutes * 60;
    let rows = state.instance.samples(since, minutes + 10).unwrap_or_default();
    Json(json!({ "samples": rows }))
}

/// **What is wrong**, in words.
///
/// The disk first: the warning comes while there is still room, because a
/// disk that is full has already stopped the instance. The memory second:
/// the process against the budget it may use.
fn warnings(
    state: &AppState,
    disk_free: Option<u64>,
    disk_total: Option<u64>,
    rss: Option<u64>,
    limit: Option<u64>,
) -> Vec<Warning> {
    let mut out = Vec::new();

    if let Some(free) = percent(disk_free, disk_total) {
        let threshold = state.config.warn_disk_percent;
        if free <= threshold {
            out.push(Warning {
                kind: "disk".to_string(),
                message: format!(
                    "The disk the data is on is {free}% free — the threshold is {threshold}%."
                ),
                // **How urgent it is** — by how little room is left, not by
                // how far the threshold is: a threshold of 95% says "tell me
                // early", not "this is an emergency".
                severity: if free <= 5 {
                    100
                } else if free <= 15 {
                    80
                } else {
                    60
                },
            });
        }
    }

    if let Some(used) = percent(rss, limit) {
        let threshold = state.config.warn_memory_percent;
        if used >= threshold {
            out.push(Warning {
                kind: "memory".to_string(),
                message: format!(
                    "The process is holding {used}% of the memory it may use — the threshold is {threshold}%."
                ),
                severity: if used >= 95 { 100 } else { 60 },
            });
        }
    }

    out
}

/// One number as a percentage of another.
fn percent(part: Option<u64>, whole: Option<u64>) -> Option<u8> {
    let part = part?;
    let whole = whole?;
    if whole == 0 {
        return None;
    }
    Some(((part * 100) / whole) as u8)
}
