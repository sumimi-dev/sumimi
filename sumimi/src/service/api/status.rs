//! The instance's own health — the self-check.
//!
//! **What is wrong with the box**, in one answer: the room left on the disk
//! the data is on, the memory the process is holding against the budget, how
//! busy the machine is, and what the writer is doing.
//!
//! The numbers come from the samples the instance takes once a minute (see
//! [`crate::service::status`]), so the screen shows what happened and not only what
//! is.

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::service::api::AppState;
use crate::service::models::Warning;

/// How many minutes of samples to answer.
#[derive(Debug, Deserialize)]
pub struct SamplesQuery {
    #[serde(default)]
    pub minutes: Option<i64>,
}

/// `GET /api/status` — the instance's own health, and what is wrong with it.
pub async fn status(State(state): State<AppState>) -> Json<Value> {
    let sample = state.instance.last_sample().unwrap_or(None);
    let machine = crate::service::machine::machine();

    let disk_free = sample.as_ref().and_then(|s| s.disk_free);
    let disk_total = sample.as_ref().and_then(|s| s.disk_total);
    let rss = crate::service::rss::current_rss_portable();
    let limit = machine.ram_limit_bytes.or(machine.ram_bytes);

    let warnings = warnings(&state, disk_free, disk_total, rss, limit);

    Json(json!({
        "ok": warnings.is_empty(),
        // **How much space each website takes** ⇒ ⇒ (the hot file and the
        // cold shards ⇒ ⇒) ⇒ ⇒.
        "sites": site_sizes(&state.config),
        "disk": {
            "free": disk_free,
            "total": disk_total,
            "percent": percent(disk_free, disk_total),
        },
        "memory": {
            "rss": rss,
            "peak": crate::service::rss::peak_rss(),
            "limit": limit,
            "percent": percent(rss, limit),
            // **The limit is a budget only when the machine was given one**
            // ⇒ ⇒ ⇒ (without one it is the memory of the whole machine ⇒
            // ⇒ ⇒ — and a threshold against that can never fire ⇒ ⇒ ⇒) ⇒
            // ⇒ ⇒.
            "budget": machine.ram_limit_bytes.is_some(),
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
    // **A month is the most the machine is asked for** ⇒ ⇒ (the samples are
    // kept anyway ⇒ ⇒ — this is how much of them is drawn ⇒ ⇒) ⇒ ⇒.
    let minutes = query.minutes.unwrap_or(120).clamp(1, 31 * 24 * 60);
    let end = chrono::Utc::now().naive_utc();
    let start = end - chrono::Duration::minutes(minutes);
    let since = start.and_utc().timestamp();
    let rows = state.instance.samples(since, minutes + 10).unwrap_or_default();

    // **The buckets follow the dashboard's rule** ⇒ ⇒ ⇒ (the same window, the
    // same cut ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — so the traffic and the samples land in the
    // same buckets ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let range = crate::service::storage::TimeRange { start, end };
    let kind = crate::service::query::granularity_for(&range);
    let buckets = bucket_samples(&rows, &range);

    // **Every sample says which bucket it is in** ⇒ ⇒ ⇒ (the traffic says it
    // too ⇒ ⇒ ⇒ — so the two line up without counting ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    let samples: Vec<Value> = buckets
        .iter()
        .filter_map(|row| {
            let at = chrono::DateTime::from_timestamp(row.moment, 0)?;
            Some(json!({
                "moment": row.moment,
                "bucket": bucket_text(at.naive_utc(), kind),
                "load": row.load,
                "diskFree": row.disk_free,
                "diskTotal": row.disk_total,
                "ramTotal": row.ram_total,
                "rss": row.rss,
                "peakRss": row.peak_rss,
                "queued": row.queued,
                "dropped": row.dropped,
            }))
        })
        .collect();

    // **The instance's own traffic** ⇒ ⇒ ⇒ (the dashboard is a website of
    // the instance ⇒ ⇒ ⇒ — the panel collects itself ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    let traffic = self_traffic(&state, &range);

    Json(json!({ "samples": samples, "traffic": traffic }))
}

/// The name of a bucket — **the same shape the queries write.**
fn bucket_text(at: chrono::NaiveDateTime, kind: crate::service::query::Granularity) -> String {
    match kind {
        crate::service::query::Granularity::Hour => at.format("%Y-%m-%dT%H:00:00Z").to_string(),
        crate::service::query::Granularity::Month => at.format("%Y-%m-01T00:00:00Z").to_string(),
        _ => at.format("%Y-%m-%dT00:00:00Z").to_string(),
    }
}

/// The samples, cut into the buckets of the window.
///
/// **The last sample of a bucket is the bucket** ⇒ ⇒ (the disk and the memory
/// are levels, not rates ⇒ ⇒ — the last reading is the state of the machine
/// at the end of the bucket ⇒ ⇒) ⇒ ⇒.
fn bucket_samples(
    rows: &[crate::service::models::Sample],
    range: &crate::service::storage::TimeRange,
) -> Vec<crate::service::models::Sample> {
    let kind = crate::service::query::granularity_for(range);
    let mut out: Vec<crate::service::models::Sample> = Vec::new();
    for row in rows {
        let at = match chrono::DateTime::from_timestamp(row.moment, 0) {
            Some(at) => at.naive_utc(),
            None => continue,
        };
        let start = bucket_start(at, kind).and_utc().timestamp();
        match out.last_mut() {
            Some(last) if last.moment == start => {
                // **The last reading wins** ⇒ ⇒ (the levels are the state at
                // the end of the bucket ⇒ ⇒) ⇒ ⇒.
                let _ = std::mem::replace(last, row.clone());
                last.moment = start;
            }
            _ => out.push(crate::service::models::Sample {
                moment: start,
                ..row.clone()
            }),
        }
    }
    out
}

/// The start of the bucket a moment falls into — **the server's own rule.**
///
/// The week starts on Monday ⇒ ⇒ (the same rule the queries use ⇒ ⇒) ⇒ ⇒, and
/// the month starts on its first day ⇒ ⇒ ⇒.
fn bucket_start(at: chrono::NaiveDateTime, kind: crate::service::query::Granularity) -> chrono::NaiveDateTime {
    use chrono::{Datelike, Timelike};
    match kind {
        crate::service::query::Granularity::Hour => {
            at.date()
                .and_time(chrono::NaiveTime::from_hms_opt(at.hour(), 0, 0).unwrap_or_default())
        }
        crate::service::query::Granularity::Day => at.date().and_time(chrono::NaiveTime::MIN),
        crate::service::query::Granularity::Week => {
            let day = at.date();
            let monday = day - chrono::Duration::days(day.weekday().num_days_from_monday() as i64);
            monday.and_time(chrono::NaiveTime::MIN)
        }
        crate::service::query::Granularity::Month => chrono::NaiveDate::from_ymd_opt(at.year(), at.month(), 1)
            .unwrap_or_else(|| at.date())
            .and_time(chrono::NaiveTime::MIN),
    }
}

/// The instance's own traffic — **the visits and the visitors of the panel.**
///
/// **It is the same website as any other** ⇒ ⇒ (the one the panel collects
/// itself for ⇒ ⇒ ⇒) ⇒ ⇒ — so the numbers are the numbers, not a special
/// case ⇒ ⇒ ⇒.
fn self_traffic(state: &AppState, range: &crate::service::storage::TimeRange) -> Vec<Value> {
    let id = match state.instance.setting("self_site") {
        Ok(Some(id)) if !id.is_empty() => id,
        _ => return Vec::new(),
    };

    let mut visits_query = crate::service::storage::ReportQuery::new(&id, *range);
    visits_query.metric = Some("views".to_string());
    let visits = state.storage.timeseries(&visits_query).unwrap_or_default();

    let mut visitors_query = crate::service::storage::ReportQuery::new(&id, *range);
    visitors_query.metric = Some("visitors".to_string());
    let visitors = state.storage.timeseries(&visitors_query).unwrap_or_default();

    visits
        .iter()
        .map(|row| {
            let people = visitors
                .iter()
                .find(|other| other.name == row.name)
                .map(|other| other.value)
                .unwrap_or(0);
            json!({
                "bucket": row.name,
                "visits": row.value,
                "visitors": people,
            })
        })
        .collect()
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

/// The space each website takes — **the hot file and the cold shards.**
///
/// **They are counted on the disk** ⇒ ⇒ (the file the website writes into
/// ⇒ ⇒, and the shards that were taken out of it ⇒ ⇒) ⇒ ⇒ — so the answer
/// is the space it really takes ⇒ ⇒, not a number somebody remembered ⇒ ⇒.
fn site_sizes(config: &crate::service::config::Config) -> Vec<Value> {
    use std::collections::HashMap;

    let data = &config.paths.data;
    let orgs = crate::service::db::orgs_dir(data);
    // **The old shape** — the sites that have no org yet.
    let hot = crate::service::db::sites_dir(data);
    let cold = crate::service::db::cold_dir(data);

    let mut hot_sizes: HashMap<String, u64> = HashMap::new();
    let mut cold_sizes: HashMap<String, u64> = HashMap::new();

    // **The hot files** ⇒ ⇒ — in the orgs' folders ⇒ ⇒, and the name is the
    // site's own id ⇒ ⇒.
    if let Ok(orgs) = std::fs::read_dir(&orgs) {
        for org in orgs.flatten() {
            let sites = org.path().join("data").join("sites");
            if let Ok(entries) = std::fs::read_dir(&sites) {
                for entry in entries.flatten() {
                    let id = entry
                        .path()
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                    *hot_sizes.entry(id).or_insert(0) += size;
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(&hot) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("s_") {
                continue;
            }
            // **The name carries the id** ⇒ ⇒ — the id has dashes in the
            // file name ⇒ ⇒, so the first thirty-six characters are it ⇒ ⇒.
            let id = name[2..].get(..36).unwrap_or("").replace('_', "-");
            if id.len() != 36 {
                continue;
            }
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            *hot_sizes.entry(id).or_insert(0) += size;
        }
    }

    // **The cold shards** ⇒ ⇒ — in the orgs' folders ⇒ ⇒, one directory per
    // website ⇒ ⇒.
    if let Ok(orgs) = std::fs::read_dir(&orgs) {
        for org in orgs.flatten() {
            let versions = org.path().join("data").join("cold");
            if let Ok(versions) = std::fs::read_dir(&versions) {
                for version in versions.flatten() {
                    let dir = version.path();
                    if !dir.is_dir() {
                        continue;
                    }
                    if let Ok(websites) = std::fs::read_dir(&dir) {
                        for website in websites.flatten() {
                            let id = website.file_name().to_string_lossy().to_string();
                            let size = dir_size(&website.path());
                            *cold_sizes.entry(id).or_insert(0) += size;
                        }
                    }
                }
            }
        }
    }
    // **The old shape** — the instance's own cold tree.
    if let Ok(versions) = std::fs::read_dir(&cold) {
        for version in versions.flatten() {
            let dir = version.path();
            if !dir.is_dir() {
                continue;
            }
            if let Ok(websites) = std::fs::read_dir(&dir) {
                for website in websites.flatten() {
                    let id = website.file_name().to_string_lossy().to_string();
                    let size = dir_size(&website.path());
                    *cold_sizes.entry(id).or_insert(0) += size;
                }
            }
        }
    }

    let mut ids: Vec<String> = hot_sizes.keys().cloned().collect();
    for id in cold_sizes.keys() {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids.sort();
    ids.into_iter().map(|id| {
        let hot = hot_sizes.get(&id).copied().unwrap_or(0);
        let cold = cold_sizes.get(&id).copied().unwrap_or(0);
        json!({ "id": id, "hot": hot, "cold": cold, "total": hot + cold })
    }).collect()
}

/// The size of a directory, in bytes.
fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            total += if child.is_dir() {
                dir_size(&child)
            } else {
                entry.metadata().map(|meta| meta.len()).unwrap_or(0)
            };
        }
    }
    total
}
