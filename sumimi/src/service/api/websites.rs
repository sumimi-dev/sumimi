//! Website management endpoints.

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::service::api::AppState;
use crate::service::auth::AuthUser;
use crate::service::error::ApiError;
use crate::service::models::{CreateWebsite, TransferWebsite, UpdateWebsite, Website};
use crate::service::storage::WebsitePatch;

/// `GET /api/websites` — list websites.
///
/// **Only the caller's own** — the websites of the orgs they are a member of.
/// The instance's admin role does not add one: the operator runs the machine;
/// the traffic is the tenant's.
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<Website>>, ApiError> {
    let mine = state.caller_websites(&user.username)?;
    let websites = state
        .storage
        .websites()?
        .into_iter()
        .filter(|website| mine.iter().any(|id| id == &website.id))
        .collect();
    Ok(Json(websites))
}

/// `GET /api/switches` — the switches a website may set.
///
/// **The list is the server's** — the same one the API validates a site's
/// settings against — so the dashboard cannot offer a switch the server does
/// not know, and the two cannot drift apart.
pub async fn switches(State(state): State<AppState>) -> Json<serde_json::Value> {
    let switches: Vec<serde_json::Value> = crate::service::settings::SWITCHES
        .iter()
        .map(|switch| {
            // **The instance's default** — what a site that says nothing
            // gets. The dashboard shows it, so "the default" is never a word
            // without a value behind it.
            let default = match switch.kind {
                crate::service::settings::Kind::Flag => {
                    serde_json::Value::Bool(state.switch(&serde_json::Value::Null, switch.name))
                }
                crate::service::settings::Kind::Word => match state
                    .switch_word(&serde_json::Value::Null, switch.name)
                {
                    Some(word) => serde_json::Value::String(word),
                    None => serde_json::Value::Null,
                },
            };
            // **The deployment's own value** — the environment. It is where
            // the default starts, and what a website that says nothing
            // follows when the instance has not said something either.
            let deployment = match switch.kind {
                crate::service::settings::Kind::Flag => {
                    serde_json::Value::Bool(state.config.switch(&serde_json::Value::Null, switch.name))
                }
                crate::service::settings::Kind::Word => match state
                    .config
                    .switch_word(&serde_json::Value::Null, switch.name)
                {
                    Some(word) => serde_json::Value::String(word),
                    None => serde_json::Value::Null,
                },
            };
            serde_json::json!({
                "name": switch.name,
                "what": switch.what,
                "kind": match switch.kind {
                    crate::service::settings::Kind::Flag => "flag",
                    crate::service::settings::Kind::Word => "word",
                },
                "default": default,
                "deployment": deployment,
            })
        })
        .collect();
    Json(serde_json::json!({ "switches": switches }))
}

/// `PUT /api/switches` — **the instance's own defaults**.
///
/// The environment is where they start; what is set here is what the
/// collection path reads from now on, and it takes effect at once.
pub async fn put_switches(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let Some(map) = body.as_object() else {
        return Err(ApiError::BadRequest("the settings must be an object".into()));
    };

    // **Only our own switches** — a name we do not know is a mistake, and it
    // is caught here rather than silently doing nothing.
    for name in map.keys() {
        if !crate::service::settings::SWITCHES.iter().any(|s| s.name == name) {
            return Err(ApiError::BadRequest(format!("unknown switch: {name}")));
        }
    }

    // Kept with the instance ⇒ it survives a restart.
    state.instance.set_setting("switches", &body.to_string())?;

    // And used from now on.
    {
        let mut current = state
            .switch_defaults
            .write()
            .map_err(|_| ApiError::Internal("the defaults are locked".into()))?;
        *current = map.clone();
    }

    Ok(switches(State(state)).await)
}

/// `POST /api/websites` — create a website.
pub async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<CreateWebsite>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("name must not be empty".into()));
    }
    let domain = request
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    // **The site belongs to an org** — the tenant. The caller says which one
    // when they say something; otherwise it is the first org they are a member
    // of. **A site with no org belongs to nobody**, and a site nobody can see
    // is not a site — so an account with no org cannot make one.
    let org = match request.org_id.as_deref() {
        Some(org_id) => {
            let orgs = state.caller_orgs(&user.username)?;
            if !orgs.iter().any(|id| id == org_id) {
                return Err(ApiError::NotFound("no such org".into()));
            }
            org_id.to_string()
        }
        None => match state.caller_orgs(&user.username)?.into_iter().next() {
            Some(org) => org,
            None => {
                return Err(ApiError::BadRequest(
                    "you are not a member of any org".into(),
                ))
            }
        },
    };

    let website = state.storage.create_website(
        name,
        domain.as_deref(),
        state.config.retention_days,
        state.config.region_header.as_deref(),
        &org,
    )?;
    state.instance.set_website_org(&website.id, &org)?;
    // **The switches may be set right away** — a site that is born with them
    // does not have to be born and then changed.
    let website = match request.settings.as_ref() {
        Some(settings) => {
            if let Err(message) = crate::service::settings::validate(settings) {
                return Err(ApiError::BadRequest(message));
            }
            state.storage.update_website(
                &website.id,
                &WebsitePatch {
                    settings: Some(settings.clone()),
                    ..Default::default()
                },
            )?
        }
        None => website,
    };

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": website.id,
            "websiteId": website.id,
            "name": website.name,
            "domain": website.domain,
            "createdAt": website.created_at,
            "updatedAt": website.updated_at,
            "retentionDays": website.retention_days,
            "settings": website.settings,
        })),
    ))
}

/// `POST /api/websites/{id}/transfer` — move the website to another org.
///
/// **Umami's rule**: a website is not *added* to a team — it is *transferred*
/// there, and the team has no endpoint that adds one. The website leaves its
/// old org by the same move.
///
/// **The caller must be able to manage the org that receives it** — its owner
/// or its manager.
pub async fn transfer(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(request): Json<TransferWebsite>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // **The org that receives it** — the caller must be one of its members,
    // and one who may manage it.
    if state.org_role(&user.username, &request.org_id)?.is_none() {
        return Err(ApiError::NotFound("no such org".into()));
    }
    if !state.may_manage_org(&user.username, &request.org_id)? && user.role != "admin" {
        return Err(ApiError::BadRequest(
            "you cannot put a website into that org".into(),
        ));
    }
    // **And the website has to be there.**
    if state.storage.website(&id)?.is_none() {
        return Err(ApiError::NotFound("no such website".into()));
    }
    state.instance.set_website_org(&id, &request.org_id)?;
    // **The files move with it** — the site's facts and its shards change
    // folders, so the org that receives it holds its whole history.
    state.storage.set_website_org(&id, &request.org_id)?;
    Ok(Json(serde_json::json!({
        "id": id,
        "websiteId": id,
        "orgId": request.org_id,
    })))
}

/// `GET /api/websites/{id}` — one website.
pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Website>, ApiError> {
    state
        .storage
        .website(&id)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("website not found: {id}")))
}

/// `GET /api/websites/{id}/favicon` — the logo of the website.
///
/// **The instance fetches it** ⇒ ⇒ — the reader's browser never asks the
/// tracked site for anything ⇒ ⇒ (a site that knew who was reading the
/// dashboard would know it ⇒ ⇒). The answer is kept on disk ⇒ ⇒ — one
/// request per site, not one per reader ⇒ ⇒.
pub async fn favicon(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let website = state
        .storage
        .website(&id)?
        .ok_or_else(|| ApiError::NotFound(format!("website not found: {id}")))?;
    let domain = website.domain.clone().unwrap_or_default();
    let dir = state.config.paths.dir.clone();

    // **The fetch waits for the site** ⇒ ⇒ — so it does not wait on one of
    // the runtime's threads ⇒ ⇒.
    let key = id.clone();
    let found = tokio::task::spawn_blocking(move || crate::service::favicon::get(&dir, &key, &domain))
        .await
        .map_err(ApiError::internal)?;

    let (bytes, kind) =
        found.ok_or_else(|| ApiError::NotFound(format!("no icon for {id}")))?;

    Ok((
        [
            (header::CONTENT_TYPE, kind.to_string()),
            (
                header::CACHE_CONTROL,
                format!("public, max-age={}", crate::service::favicon::MAX_AGE),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// `PUT /api/websites/{id}` — update a website.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<UpdateWebsite>,
) -> Result<Json<Website>, ApiError> {
    // **The switches are checked** — a name that is not ours is a mistake,
    // and it is caught here rather than silently doing nothing.
    if let Some(settings) = request.settings.as_ref() {
        if let Err(message) = crate::service::settings::validate(settings) {
            return Err(ApiError::BadRequest(message));
        }
    }
    let patch = WebsitePatch {
        name: request.name.clone(),
        domain: request.domain.clone(),
        retention_days: request.retention_days,
        region_header: request.region_header.clone(),
        settings: request.settings.clone(),
    };
    Ok(Json(state.storage.update_website(&id, &patch)?))
}

/// `DELETE /api/websites/{id}` — delete a website and all of its data.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.storage.delete_website(&id)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!("website not found: {id}")))
    }
}
