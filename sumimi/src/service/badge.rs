//! The badges — **the state of a monitor, as a picture**.
//!
//! A badge is a small image that says one thing: the monitor is up, the
//! monitor is down, or the monitor was up ninety-nine per cent of the time.
//! It is the shape everybody already knows (the shields.io one), and it is
//! what a reader puts in a README or a status board.

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};

use crate::service::api::AppState;
use crate::service::uptime::{Availability, UptimeCheck, TargetState};

/// `GET /api/badge/{id}/status` — **the state of a monitor**.
pub async fn status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some((name, checks)) = target_checks(&state, &id) else {
        return badge("status", "no monitor", "#9aa4b2").into_response();
    };
    let target_state = TargetState::of(&checks, 60);
    let (message, color) = match target_state.state.as_str() {
        "up" => ("up", "#35d6a4"),
        "down" => ("down", "#ff6b81"),
        "maintenance" => ("maintenance", "#ffa657"),
        "unknown" => ("unknown", "#8497b5"),
        _ => ("none", "#8497b5"),
    };
    let _ = name;
    badge("status", message, color).into_response()
}

/// `GET /api/badge/{id}/uptime` — **the availability of a monitor**.
pub async fn uptime(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some((_, checks)) = target_checks(&state, &id) else {
        return badge("uptime", "no monitor", "#9aa4b2").into_response();
    };
    let availability = Availability::of(&checks);
    badge(
        "uptime",
        &format!("{:.2}%", availability.percent),
        if availability.percent >= 99.0 {
            "#35d6a4"
        } else if availability.percent >= 95.0 {
            "#ffa657"
        } else {
            "#ff6b81"
        },
    )
    .into_response()
}

/// **The checks of a monitor** — its name and what it was asked.
fn target_checks(state: &AppState, id: &str) -> Option<(String, Vec<UptimeCheck>)> {
    let targets = state.instance.uptime_targets().ok()?;
    let target = targets.into_iter().find(|target| target.id == id)?;
    let checks = state
        .storage
        .uptime_checks(&target.org_id, &target.id, 0, 10_000)
        .ok()?;
    Some((target.name, checks))
}

/// **One badge** — the shields.io shape: a label on the left, the message on
/// the right, one colour.
fn badge(label: &str, message: &str, color: &str) -> Response {
    let label_width = 7 + label.len() * 7;
    let message_width = 10 + message.len() * 7;
    let width = label_width + message_width;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="20" role="img" aria-label="{label}: {message}">
<title>{label}: {message}</title>
<rect width="{width}" height="20" rx="3" fill="#555"/>
<rect x="{label_width}" width="{message_width}" height="20" rx="3" fill="{color}"/>
<g fill="#fff" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11">
<text x="{label_width_half}" y="14" text-anchor="middle">{label}</text>
<text x="{message_x}" y="14" text-anchor="middle">{message}</text>
</g>
</svg>"##,
        label_width_half = label_width / 2,
        message_x = label_width + message_width / 2,
    );
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (
                header::CACHE_CONTROL,
                "no-cache, no-store, must-revalidate",
            ),
        ],
        svg,
    )
        .into_response()
}
