//! The status page — **the outside's answer**: is it up?
//!
//! It is a page of its own and it is public: the reader is not the admin.
//!
//! **Which monitors are on it** — the ones that carry the `public` tag. The
//! tag is the only list there is without a table of its own, and it is the
//! one Kuma has (a group).
//!
//! **It says what the server says** — the same states, the same numbers, the
//! same rule about what is not judged.

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};

use crate::api::AppState;
use crate::uptime::{Availability, TargetState, UptimeCheck, UptimeTarget};

/// **The tag a monitor carries to be on the status page.**
const PUBLISHED: &str = "public";

/// `GET /status` — the status page.
pub async fn page(State(state): State<AppState>) -> Response {
    let html = render(&state);
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

/// **The page itself.**
fn render(state: &AppState) -> String {
    let page = state.instance.uptime_status_page().unwrap_or(None);
    let title = page
        .as_ref()
        .map(|page| page.title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "Status".to_string());
    let description = page
        .as_ref()
        .map(|page| page.description.trim().to_string())
        .unwrap_or_default();
    let targets = published_targets(state);

    let mut rows = String::new();
    let mut up = 0;
    let mut down = 0;
    let mut unknown = 0;
    for (target, checks) in &targets {
        let availability = Availability::of(checks);
        let target_state = TargetState::of(checks, 60);
        match target_state.state.as_str() {
            "up" => up += 1,
            "down" => down += 1,
            _ => unknown += 1,
        }
        rows.push_str(&row(target, &target_state, &availability));
    }

    let summary = if targets.is_empty() {
        "Nothing is published yet.".to_string()
    } else if down == 0 && unknown == 0 {
        "Everything is up.".to_string()
    } else {
        format!("{down} down, {unknown} not known, {up} up.")
    };

    let description_block = if description.is_empty() {
        String::new()
    } else {
        format!("<p class=\"description\">{}</p>", escape(&description))
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title}</title>
<style>
:root {{ color-scheme: dark; }}
body {{ margin: 0; padding: 32px 20px; background: #0b0e14; color: #e6e9ef;
  font-family: ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif; }}
main {{ max-width: 720px; margin: 0 auto; }}
h1 {{ font-size: 20px; margin: 0 0 4px; }}
p.summary {{ color: #9aa4b2; margin: 0 0 24px; }}
p.description {{ color: #9aa4b2; margin: -14px 0 24px; }}
ul {{ list-style: none; padding: 0; margin: 0; }}
li {{ display: flex; align-items: baseline; gap: 12px; padding: 10px 0;
  border-bottom: 1px solid #1d2430; }}
.name {{ font-weight: 600; }}
.state {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 13px; }}
.state.up {{ color: #37c98b; }}
.state.down {{ color: #ef6b6b; }}
.state.unknown {{ color: #e2b341; }}
.percent {{ margin-left: auto; color: #9aa4b2; font-size: 13px; }}
</style>
</head>
<body>
<main>
<h1>{title}</h1>
<p class="summary">{summary}</p>
{description_block}
<ul>
{rows}</ul>
</main>
</body>
</html>
"#
    )
}

/// **One monitor on the page.**
fn row(target: &UptimeTarget, state: &TargetState, availability: &Availability) -> String {
    let percent = if availability.checks == 0
        // **Nothing could be said** — every check was one we could not make —
        // is not zero per cent, it is nothing said yet.
        || (availability.unknown > 0 && availability.unknown == availability.checks)
    {
        "—".to_string()
    } else {
        format!("{:.2}%", availability.percent)
    };
    format!(
        r#"<li><span class="name">{}</span><span class="state {}">{}</span><span class="percent">{}</span></li>"#,
        escape(&target.name),
        escape(&state.state),
        escape(&state.state),
        percent
    )
}

/// **The monitors that are published** — the ones with the `public` tag, and
/// the checks of each.
fn published_targets(state: &AppState) -> Vec<(UptimeTarget, Vec<UptimeCheck>)> {
    let targets = state.instance.uptime_targets().unwrap_or_default();
    let since = crate::db::now().and_utc().timestamp() - 24 * 60 * 60;
    let mut out = Vec::new();
    for target in targets {
        if !is_published(&target) {
            continue;
        }
        let checks = state
            .storage
            .uptime_checks(&target.org_id, &target.id, since, 10_000)
            .unwrap_or_default();
        out.push((target, checks));
    }
    out
}

/// **Does the monitor carry the `public` tag?**
fn is_published(target: &UptimeTarget) -> bool {
    let tags: Vec<String> = serde_json::from_str(&target.tags).unwrap_or_default();
    tags.iter()
        .any(|tag| tag.trim().eq_ignore_ascii_case(PUBLISHED))
}

/// **The text, with the characters that would break the page taken out.**
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
