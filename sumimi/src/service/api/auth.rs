//! Authentication endpoints.

use serde::Deserialize;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;

use crate::service::api::AppState;
use crate::service::auth::AuthUser;
use crate::service::error::ApiError;
use crate::service::models::{LoginRequest, LoginResponse, User};

/// `POST /api/login` — exchange credentials for a token.
pub async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let user = state.instance.account(&request.username)?;

    let Some(user) = user else {
        // The same message as a wrong password, so the endpoint does not leak which
        // usernames exist.
        return Err(ApiError::BadRequest(
            "invalid username or password".into(),
        ));
    };

    if !crate::service::auth::verify_password(&request.password, &user.password_hash) {
        // Record the attempt — successful or not — so the instance knows who tried.
        let _ = state.instance.record_login(
            &request.username,
            false,
            None,
            None,
        );
        return Err(ApiError::BadRequest(
            "invalid username or password".into(),
        ));
    }

    let token = crate::service::auth::issue_token(&state.jwt_secret, &user.id, &user.username, &user.role)?;
    let _ = state.instance.record_login(&request.username, true, None, None);

    Ok(Json(LoginResponse {
        token,
        user: User {
            id: user.id,
            username: user.username,
            role: user.role,
            created_at: user.created_at,
        },
    }))
}

/// `POST /api/auth/refresh` — issue a fresh token for a valid one.
pub async fn refresh(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<LoginResponse>, ApiError> {
    let token = crate::service::auth::issue_token(&state.jwt_secret, &user.id, &user.username, &user.role)?;

    let created_at = state
        .instance
        .account(&user.username)?
        .map(|u| u.created_at)
        .unwrap_or_else(crate::service::db::now);

    Ok(Json(LoginResponse {
        token,
        user: User {
            id: user.id,
            username: user.username,
            role: user.role,
            created_at,
        },
    }))
}

/// The body of a new API key.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyRequest {
    /// The name the owner gives it.
    pub name: String,
}

/// `GET /api/me/api-keys` — the account's keys.
///
/// **Without the keys themselves** — only the prefix is kept, so a reader can
/// tell them apart but nobody can read them back.
pub async fn api_keys(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(serde_json::json!({
        "apiKeys": state.instance.api_keys(&user.username)?,
    })))
}

/// `POST /api/me/api-keys` — make a key.
///
/// **The key comes back once.** It is hashed before it is stored, so a lost
/// key is a new key, not a recovered one.
pub async fn create_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<ApiKeyRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let (key, secret) = state
        .instance
        .create_api_key(&user.username, &request.name)
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": key.id,
            "name": key.name,
            "prefix": key.prefix,
            "createdAt": key.created_at,
            "key": secret,
        })),
    ))
}

/// `DELETE /api/me/api-keys/{id}` — delete a key.
pub async fn delete_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.instance.delete_api_key(&user.username, &id)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("no such key".into()))
    }
}

/// `GET /api/me` — the authenticated user.
pub async fn me(user: AuthUser) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(serde_json::json!({
        "id": user.id,
        "username": user.username,
        "role": user.role,
    })))
}
