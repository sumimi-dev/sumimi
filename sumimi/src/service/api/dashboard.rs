//! The dashboard's own settings — **the instance's, not a website's**.
//!
//! What the wall remembers for the instance: the order of the websites on it,
//! and whatever else a screen wants to keep between visits.
//!
//! It lives in the instance's own store ⇒ ⇒ **every browser that looks at the
//! same instance sees the same wall**.

use axum::extract::State;
use axum::Json;
use serde_json::Value;

use crate::service::api::AppState;
use crate::service::error::ApiError;

/// The key the dashboard's settings are stored under.
const KEY: &str = "dashboard";

/// `GET /api/dashboard` — the dashboard's settings.
pub async fn get(State(state): State<AppState>) -> Json<Value> {
    let stored = state.instance.setting(KEY).ok().flatten().unwrap_or_default();
    let settings: Value = serde_json::from_str(&stored)
        .unwrap_or_else(|_| Value::Object(serde_json::Map::new()));
    Json(settings)
}

/// `PUT /api/dashboard` — the dashboard's settings.
///
/// **The whole object replaces the old one** — the same rule the website's
/// settings follow.
pub async fn put(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    state.instance.set_setting(KEY, &body.to_string())?;
    Ok(Json(body))
}
