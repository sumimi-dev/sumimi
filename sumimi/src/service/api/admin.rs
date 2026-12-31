//! The control plane: the log, the Search Console import, the saved reports and
//! the assistant's conversations.
//!
//! These are the things an instance keeps that are **not** analytics. They live
//! in the instance store — a small, transactional database of their own — so
//! they survive an analytics rebuild and can be backed up in a second.
//!
//! The endpoints here are the visible side of that store: what a site owner can
//! look at, import and save.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::service::api::stats::run_report;
use crate::service::api::AppState;
use crate::service::auth::AuthUser;
use crate::service::error::ApiError;
use crate::service::instance::{ChatMessage, GscRow, ImportReport, LogEntry, Snapshot};
use crate::service::models::ReportSpec;

// --------------------------------------------------------------------------------------
// The log
// --------------------------------------------------------------------------------------

/// The query of the log endpoint.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    /// Only the lines of this kind (`login`, `website`, `import`, …).
    #[serde(default)]
    pub kind: Option<String>,
    /// How many lines to return.
    #[serde(default)]
    pub limit: Option<i64>,
}

/// `GET /api/logs` — what happened in this instance.
pub async fn logs(
    State(state): State<AppState>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<LogEntry>>, ApiError> {
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    Ok(Json(state.instance.logs(query.kind.as_deref(), limit)?))
}

/// `GET /api/debug` — whether the instance's debug mode is on.
pub async fn debug_mode(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "enabled": crate::service::debug::enabled(state.instance.as_ref()),
    }))
}

/// `PUT /api/debug` — turn the debug mode on or off.
///
/// **The switch is the instance's own** ⇒ ⇒ — it lives with the instance's
/// settings ⇒ ⇒, so it survives a restart and belongs to the instance ⇒ ⇒.
pub async fn set_debug_mode(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let on = body
        .get("enabled")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    crate::service::debug::set(state.instance.as_ref(), on).map_err(ApiError::internal)?;
    Ok(Json(serde_json::json!({ "enabled": on })))
}

/// `POST /api/logs` — write a line to the log.
pub async fn write_log(
    State(state): State<AppState>,
    Json(entry): Json<LogEntry>,
) -> Result<StatusCode, ApiError> {
    state.instance.log(&entry)?;
    Ok(StatusCode::NO_CONTENT)
}

// --------------------------------------------------------------------------------------
// The Search Console import
// --------------------------------------------------------------------------------------

/// The body of a Search Console import.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GscImport {
    /// The website the rows belong to.
    pub website: String,
    /// The rows.
    pub rows: Vec<GscRow>,
    /// Where the rows came from (a file name).
    #[serde(default)]
    pub source: Option<String>,
}

/// `POST /api/gsc/import` — import a Search Console export.
///
/// **All or nothing**: the whole file lands in one transaction, so a dump that
/// fails halfway does not leave half a week of rows behind.
pub async fn import_gsc(
    State(state): State<AppState>,
    Json(import): Json<GscImport>,
) -> Result<Json<ImportReport>, ApiError> {
    let report = state
        .instance
        .import_gsc(&import.website, &import.rows, import.source.as_deref())?;
    state.instance.log(&LogEntry {
        at: crate::service::db::now(),
        level: "info".to_string(),
        kind: "import".to_string(),
        actor: None,
        website_id: Some(import.website.clone()),
        message: format!("imported {} Search Console rows", report.rows),
        data: None,
    })?;
    Ok(Json(report))
}

/// `GET /api/websites/{id}/gsc` — the imported rows, newest day first.
pub async fn gsc_rows(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<GscRow>>, ApiError> {
    let limit = query.limit.unwrap_or(500).clamp(1, 5000);
    Ok(Json(state.instance.gsc_rows(&id, limit)?))
}

/// `GET /api/websites/{id}/gsc/imports` — what was imported, and when.
pub async fn gsc_imports(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ImportReport>>, ApiError> {
    Ok(Json(state.instance.gsc_imports(&id)?))
}

// --------------------------------------------------------------------------------------
// The saved reports (snapshots)
// --------------------------------------------------------------------------------------

/// The body of a snapshot: a name and the report to save.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRequest {
    /// The name to save it under.
    pub name: String,
    /// The report — what to run.
    pub spec: ReportSpec,
}

/// `GET /api/snapshots` — the saved reports.
pub async fn snapshots(
    State(state): State<AppState>,
) -> Result<Json<Vec<Snapshot>>, ApiError> {
    Ok(Json(state.instance.snapshots()?))
}

/// `POST /api/snapshots` — run a report and save it under a name.
///
/// The report is run **now**, and both the question and the answer are stored —
/// so the saved report can be looked at later, and run again when the data has
/// moved on.
pub async fn save_snapshot(
    State(state): State<AppState>,
    Json(request): Json<SnapshotRequest>,
) -> Result<Json<Snapshot>, ApiError> {
    let name = request.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::BadRequest("the snapshot needs a name".into()));
    }
    let result = run_report(state.storage.as_ref(), &request.spec)?;
    let query = serde_json::to_string(&request.spec)?;
    let snapshot = state.instance.save_snapshot(&name, &query, &result.to_string())?;
    state.instance.log(&LogEntry {
        at: crate::service::db::now(),
        level: "info".to_string(),
        kind: "snapshot".to_string(),
        actor: None,
        website_id: Some(request.spec.website.clone()),
        message: format!("saved the report '{name}'"),
        data: None,
    })?;
    Ok(Json(snapshot))
}

/// `POST /api/snapshots/{name}/run` — run a saved report again.
///
/// The stored question is run against the data **as it is now**, and the answer
/// replaces the old one: a saved report is a saved question, not a saved number.
pub async fn run_snapshot(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Snapshot>, ApiError> {
    let snapshots = state.instance.snapshots()?;
    let snapshot = snapshots
        .into_iter()
        .find(|snapshot| snapshot.name == name)
        .ok_or_else(|| ApiError::NotFound(format!("no snapshot named '{name}'")))?;

    let spec: ReportSpec = serde_json::from_str(&snapshot.query)
        .map_err(|err| ApiError::BadRequest(format!("the saved report is broken: {err}")))?;
    let result = run_report(state.storage.as_ref(), &spec)?;
    Ok(Json(state.instance.save_snapshot(
        &name,
        &snapshot.query,
        &result.to_string(),
    )?))
}

/// `DELETE /api/snapshots/{name}` — forget a saved report.
pub async fn delete_snapshot(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.instance.delete_snapshot(&name)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!("no snapshot named '{name}'")))
    }
}

// --------------------------------------------------------------------------------------
// The assistant's conversations
// --------------------------------------------------------------------------------------

/// The body of a new conversation.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    /// The website the conversation is about.
    #[serde(default)]
    pub website: Option<String>,
    /// The title of the conversation.
    #[serde(default)]
    pub title: Option<String>,
}

/// The body of a message.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageRequest {
    /// Who is speaking: `user` or `assistant`.
    pub role: String,
    /// What was said.
    pub content: String,
    /// Anything else, as JSON.
    #[serde(default)]
    pub data: Option<String>,
}

/// `GET /api/chat/sessions` — the conversations.
pub async fn chat_sessions(
    State(state): State<AppState>,
) -> Result<Json<Vec<crate::service::instance::ChatSession>>, ApiError> {
    Ok(Json(state.instance.chat_sessions()?))
}

/// `POST /api/chat/sessions` — start a conversation.
pub async fn start_chat(
    State(state): State<AppState>,
    Json(request): Json<ChatRequest>,
) -> Result<Json<crate::service::instance::ChatSession>, ApiError> {
    Ok(Json(state.instance.chat_session(
        request.website.as_deref(),
        request.title.as_deref(),
    )?))
}

/// `GET /api/chat/sessions/{id}` — the messages of a conversation, oldest first.
pub async fn chat_messages(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ChatMessage>>, ApiError> {
    Ok(Json(state.instance.chat_messages(&id)?))
}

/// `POST /api/chat/sessions/{id}/messages` — say something.
pub async fn say(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<ChatMessageRequest>,
) -> Result<Json<ChatMessage>, ApiError> {
    Ok(Json(state.instance.chat_message(
        &id,
        &request.role,
        &request.content,
        request.data.as_deref(),
    )?))
}

/// The body of a question.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRequest {
    /// The question.
    pub question: String,
    /// The website the question is about. Defaults to the one of the session.
    #[serde(default)]
    pub website: Option<String>,
}

/// `POST /api/websites/{id}/ask` — ask a question, get an answer.
///
/// The one-shot version of the chat: the same analyst, without the
/// conversation. A question does not have to be a conversation — an agent asks
/// one and gets the numbers back.
///
/// The website may be named by its id or by its domain.
pub async fn ask_website(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<AskRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let question = request.question.trim();
    if question.is_empty() {
        return Err(ApiError::BadRequest("the question is empty".into()));
    }

    let meta = state.website_meta(&id)?;

    let answer = crate::service::analyst::ask(
        state.storage.as_ref(),
        &meta.id,
        question,
        crate::service::db::now(),
    )?;

    Ok(Json(serde_json::json!({
        "text": answer.text,
        "facts": answer.facts,
        "report": answer.report,
    })))
}

/// `POST /api/chat/sessions/{id}/ask` — ask a question, get an answer.
///
/// The question is turned into a report, the report is run, and the answer is
/// written from the numbers that came back — so the answer cannot disagree with
/// the dashboard. The question and the answer are both kept in the conversation.
pub async fn ask(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<AskRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let question = request.question.trim();
    if question.is_empty() {
        return Err(ApiError::BadRequest("the question is empty".into()));
    }

    // The website comes from the request, or from the conversation it is asked in.
    let session = state
        .instance
        .chat_sessions()?
        .into_iter()
        .find(|session| session.id == id)
        .ok_or_else(|| ApiError::NotFound(format!("no conversation '{id}'")))?;
    let website = request
        .website
        .or(session.website_id.clone())
        .ok_or_else(|| ApiError::BadRequest("the question is about which website?".into()))?;

    let answer = crate::service::analyst::ask(state.storage.as_ref(), &website, question, crate::service::db::now())?;

    // The question and the answer are both part of the conversation.
    state.instance.chat_message(&id, "user", question, None)?;
    let message = state.instance.chat_message(
        &id,
        "assistant",
        &answer.text,
        Some(&serde_json::to_string(&answer.facts)?),
    )?;

    Ok(Json(serde_json::json!({
        "message": message,
        "facts": answer.facts,
        "report": answer.report,
    })))
}

// --------------------------------------------------------------------------------------
// The teams
// --------------------------------------------------------------------------------------

/// The body of a new team.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamRequest {
    /// The name of the team.
    pub name: String,
}

/// The body of a new member.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberRequest {
    /// The account.
    pub username: String,
    /// The role in the team: `team-owner`, `team-manager`, `team-member` or
    /// `team-view-only`.
    #[serde(default)]
    pub role: Option<String>,
}

/// The body of a join — the org's access code.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequest {
    /// The code that opens the team.
    pub access_code: String,
}

/// `GET /api/teams` — the teams of this instance.
///
/// **Only the caller's own** — the orgs they are a member of. The instance's
/// admin role does not add one: the operator runs the machine; the tenant's
/// org is the tenant's.
pub async fn teams(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<crate::service::instance::Team>>, ApiError> {
    let mine = state.caller_orgs(&user.username)?;
    let teams = state
        .instance
        .teams()?
        .into_iter()
        .filter(|team| mine.contains(&team.id))
        .collect();
    Ok(Json(teams))
}

/// `POST /api/teams` — create a team.
///
/// **The creator owns it** — a team is born with its owner (Umami's rule).
pub async fn create_team(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<TeamRequest>,
) -> Result<Json<crate::service::instance::Team>, ApiError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("the team needs a name".into()));
    }
    let team = state.instance.create_team(name)?;
    state
        .instance
        .add_member(&team.id, &user.username, crate::service::instance::TEAM_OWNER)?;
    state.instance.log(&LogEntry {
        at: crate::service::db::now(),
        level: "info".to_string(),
        kind: "team".to_string(),
        actor: None,
        website_id: None,
        message: format!("created the team '{}'", team.name),
        data: None,
    })?;
    Ok(Json(team))
}

/// `POST /api/teams/join` — join a team with its access code.
///
/// **The code is the invitation** (Umami's `access_code`): whoever has it may
/// join, as a member. The owner and the manager are the ones who see it.
pub async fn join_team(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<JoinRequest>,
) -> Result<Json<crate::service::instance::Team>, ApiError> {
    let team = state
        .instance
        .team_by_access_code(&request.access_code)?
        .ok_or_else(|| ApiError::NotFound("no such team".into()))?;
    state
        .instance
        .add_member(&team.id, &user.username, crate::service::instance::TEAM_MEMBER)?;
    Ok(Json(team))
}

/// `GET /api/teams/{id}/websites` — the websites of a team.
///
/// **The team cannot add websites to itself** (Umami's rule): a website is
/// put in a team by being transferred there.
pub async fn team_websites(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<crate::service::models::Website>>, ApiError> {
    if state.org_role(&user.username, &id)?.is_none() {
        return Err(ApiError::NotFound(format!("no team '{id}'")));
    }
    let ids = state.instance.websites_in_orgs(&[id])?;
    let websites = state
        .storage
        .websites()?
        .into_iter()
        .filter(|website| ids.iter().any(|id| id == &website.id))
        .collect();
    Ok(Json(websites))
}

/// `GET /api/teams/{id}` — one team.
pub async fn team(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<crate::service::instance::Team>, ApiError> {
    state
        .instance
        .team(&id)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("no team '{id}'")))
}

/// `DELETE /api/teams/{id}` — delete a team.
///
/// **Only the owner** may delete it (or the instance's admin) — Umami's rule.
///
/// **The org's data goes with it** ⇒ ⇒ — the folder that holds it is removed,
/// and so are the rows of the sites in it ⇒ ⇒ **so nothing of the org is left
/// behind in the instance's own files** ⇒ ⇒ ⇒. That is the sovereignty
/// promise: the org's data is one directory, and deleting the org deletes
/// the data.
pub async fn delete_team(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let role = state.org_role(&user.username, &id)?;
    if role.as_deref() != Some(crate::service::instance::TEAM_OWNER) && user.role != "admin" {
        return Err(ApiError::NotFound(format!("no team '{id}'")));
    }
    if state.instance.delete_team(&id)? {
        // **The data goes with the org.**
        state.storage.delete_org_data(&id)?;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!("no team '{id}'")))
    }
}

/// `GET /api/teams/{id}/members` — the members of a team.
pub async fn members(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<crate::service::instance::Member>>, ApiError> {
    if state.org_role(&user.username, &id)?.is_none() {
        return Err(ApiError::NotFound(format!("no team '{id}'")));
    }
    Ok(Json(state.instance.members(&id)?))
}

/// `POST /api/teams/{id}/members` — add a member, or change their role.
///
/// **Three rules, Umami's**:
///
/// 1. **Only the owner and the manager** may add or change a member;
/// 2. **the owner is not given away** — the API grants the manager, the
///    member and the view-only; the owner is the one who made the team (the
///    instance's admin may grant it, because the instance's admin is above
///    all of them);
/// 3. **the actor outranks the target** — a member may only change somebody
///    of a lower rank than their own.
pub async fn add_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(request): Json<MemberRequest>,
) -> Result<Json<crate::service::instance::Member>, ApiError> {
    let role = request
        .role
        .as_deref()
        .unwrap_or(crate::service::instance::TEAM_MEMBER);
    if !crate::service::instance::is_team_role(role) {
        return Err(ApiError::BadRequest(format!(
            "'{role}' is not a role (team-owner, team-manager, team-member, team-view-only)"
        )));
    }
    if !state.may_manage_org(&user.username, &id)? && user.role != "admin" {
        return Err(ApiError::NotFound(format!("no team '{id}'")));
    }
    if role == crate::service::instance::TEAM_OWNER && user.role != "admin" {
        return Err(ApiError::BadRequest(
            "the owner of a team cannot be given away".into(),
        ));
    }
    // **The actor outranks the target** — the rule is about changing a
    // member who is there, not about adding one.
    let members = state.instance.members(&id)?;
    if let Some(target) = members
        .iter()
        .find(|member| member.username == request.username)
    {
        let actor = state.org_role(&user.username, &id)?;
        let actor_rank = actor
            .as_deref()
            .map(crate::service::instance::team_role_rank)
            .unwrap_or(-1);
        // **The instance's admin is above the rule** — it is above all of them.
        if user.role != "admin" && actor_rank <= crate::service::instance::team_role_rank(&target.role) {
            return Err(ApiError::BadRequest(
                "you cannot change somebody of your own rank".into(),
            ));
        }
    }
    let member = state
        .instance
        .add_member(&id, &request.username, role)
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    state.instance.log(&LogEntry {
        at: crate::service::db::now(),
        level: "info".to_string(),
        kind: "team".to_string(),
        actor: None,
        website_id: None,
        message: format!("added '{}' to the team as {role}", member.username),
        data: None,
    })?;
    Ok(Json(member))
}

/// `DELETE /api/teams/{id}/members/{username}` — remove a member.
///
/// **The actor outranks the target**, and **an owner is only removed by the
/// instance's admin** (Umami's rules).
pub async fn remove_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, username)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let members = state.instance.members(&id)?;
    let Some(target) = members
        .iter()
        .find(|member| member.username == username)
        .cloned()
    else {
        return Err(ApiError::NotFound(format!(
            "'{username}' is not in the team '{id}'"
        )));
    };
    if target.role == crate::service::instance::TEAM_OWNER && user.role != "admin" {
        return Err(ApiError::BadRequest(
            "the owner of a team is only removed by the instance's admin".into(),
        ));
    }
    let actor = state.org_role(&user.username, &id)?;
    let actor_rank = actor
        .as_deref()
        .map(crate::service::instance::team_role_rank)
        .unwrap_or(-1);
    // **The instance's admin is above the rule** — it is above all of them.
    if user.role != "admin" && actor_rank <= crate::service::instance::team_role_rank(&target.role) {
        return Err(ApiError::BadRequest(
            "you cannot remove somebody of your own rank".into(),
        ));
    }
    if state.instance.remove_member(&id, &username)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!(
            "'{username}' is not in the team '{id}'"
        )))
    }
}

// --------------------------------------------------------------------------------------
// The uptime — **the servers that are watched.**
//
// The uptime is its own kind of thing: what is watched is a **server** (an
// address that answers), not a website. The websites have their own
// question — how much traffic came — and this one is "is it up".
// --------------------------------------------------------------------------------------

/// The body of an uptime target: **a server to watch.**
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRequest {
    /// The name a reader knows it by.
    #[serde(default)]
    pub name: Option<String>,
    /// The address that is asked.
    ///
    /// **A group has none** — it holds other targets, and it is not watched
    /// itself.
    #[serde(default)]
    pub url: String,
    /// **The org the target belongs to** — the caller's, when it is not
    /// named.
    #[serde(default)]
    pub org_id: Option<String>,
    /// **The kind of monitor** — Kuma's word for it.
    #[serde(default)]
    pub monitor_type: Option<String>,
    /// **How often it is asked**, in seconds. Zero means the instance's.
    #[serde(default)]
    pub interval_secs: Option<i64>,
    /// **How long one attempt may take**, in seconds. Zero means the
    /// interval times 0.8.
    #[serde(default)]
    pub timeout_secs: Option<i64>,
    /// **How many times one round tries again** — Kuma's `maxretries`.
    #[serde(default)]
    pub max_retries: Option<i64>,
    /// **How long between two tries**, in seconds.
    #[serde(default)]
    pub retry_interval_secs: Option<i64>,
    /// **What counts as up** — the rules, as one JSON object.
    #[serde(default)]
    pub rules: Option<serde_json::Value>,
    /// **The tags** — the groups a reader filters by.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// **The group it belongs to** — the tree: a target that holds other
    /// targets.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// **What the monitor says about itself.**
    #[serde(default)]
    pub description: Option<String>,
    /// **Where it sits in the list** — the smaller, the earlier.
    #[serde(default)]
    pub weight: Option<i64>,
    /// **The kind's own settings** — one JSON object.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
}

/// The window of an uptime question.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UptimeQuery {
    /// The start of the window, in milliseconds since the epoch.
    #[serde(default)]
    pub start_at: Option<i64>,
    /// The end of the window, in milliseconds since the epoch.
    #[serde(default)]
    pub end_at: Option<i64>,
    /// How many checks to return.
    #[serde(default)]
    pub limit: Option<i64>,
}

/// **The state of a target, and the checks behind it**.
///
/// **A group is the worst of its children** (Kuma's rule) — and its history
/// is theirs together: a group is not watched, so it has no checks of its own.
fn uptime_state_of(
    target: &crate::service::uptime::UptimeTarget,
    children_of: &std::collections::HashMap<String, Vec<&crate::service::uptime::UptimeTarget>>,
    checks_of: &std::collections::HashMap<String, Vec<crate::service::uptime::UptimeCheck>>,
    interval_secs: u64,
) -> (crate::service::uptime::TargetState, Vec<crate::service::uptime::UptimeCheck>) {
    let children = children_of.get(&target.id).map(|list| list.as_slice()).unwrap_or(&[]);
    if children.is_empty() {
        let checks = checks_of.get(&target.id).cloned().unwrap_or_default();
        let state = crate::service::uptime::TargetState::of(&checks, interval_secs);
        return (state, checks);
    }

    // **The children** — their states, and their checks together.
    let mut states = Vec::new();
    let mut checks = Vec::new();
    for child in children {
        let (state, child_checks) = uptime_state_of(child, children_of, checks_of, interval_secs);
        states.push(state.state);
        checks.extend(child_checks);
    }
    let worst = crate::service::uptime::group_state(&states);
    let mut state = crate::service::uptime::TargetState::of(&checks, interval_secs);
    state.state = worst;
    state.down.clear();
    state.unknown.clear();
    state.up.clear();
    (state, checks)
}

/// **The group a target may be put under** — it must exist, and it must not
/// be the target itself or one of its own descendants (the tree has no
/// cycles in it — Kuma's rule).
fn check_parent(
    targets: &[crate::service::uptime::UptimeTarget],
    id: &str,
    parent_id: &str,
) -> Result<String, ApiError> {
    let parent_id = parent_id.trim();
    if parent_id.is_empty() {
        return Ok(String::new());
    }
    if !id.is_empty() && parent_id == id {
        return Err(ApiError::BadRequest(
            "a target cannot be put under itself".into(),
        ));
    }
    if !targets.iter().any(|target| target.id == parent_id) {
        return Err(ApiError::NotFound("there is no such group".into()));
    }
    // **The descendants of the target** — the parent may not be one of them.
    // (A target that does not exist yet has none.)
    let mut descendants = Vec::new();
    if !id.is_empty() {
        let mut frontier = vec![id.to_string()];
        while let Some(current) = frontier.pop() {
            for target in targets.iter().filter(|target| target.parent_id == current) {
                if !descendants.contains(&target.id) {
                    descendants.push(target.id.clone());
                    frontier.push(target.id.clone());
                }
            }
        }
    }
    if descendants.iter().any(|child| child == parent_id) {
        return Err(ApiError::BadRequest(
            "a group cannot go under its own child".into(),
        ));
    }
    Ok(parent_id.to_string())
}

/// **The target as the page sees it** — the knobs of the monitor, and what it
/// does about itself (paused · the windows).
fn target_value(
    target: &crate::service::uptime::UptimeTarget,
    windows: &[crate::service::uptime::UptimeMaintenance],
) -> serde_json::Value {
    let mut value = serde_json::to_value(target).unwrap_or(serde_json::Value::Null);
    if let Some(object) = value.as_object_mut() {
        let control = crate::service::uptime::Control::of(target);
        object.insert(
            "paused".into(),
            serde_json::json!(control.paused.unwrap_or(false)),
        );
        // **And whether a window is over it right now** — the server's clock,
        // so the page and the server agree.
        let in_window = under_maintenance(windows, target);
        object.insert("inMaintenance".into(), serde_json::json!(in_window));
    }
    value
}

/// **Is a window over this target right now?**
fn under_maintenance(
    windows: &[crate::service::uptime::UptimeMaintenance],
    target: &crate::service::uptime::UptimeTarget,
) -> bool {
    let now = crate::service::db::now();
    windows.iter().any(|window| {
        window.covers(now) && window.targets.iter().any(|id| id == &target.id)
    })
}

/// `GET /api/uptime/targets` — the servers that are watched.
///
/// **Each one says how it is** ⇒ ⇒ ⇒ (the newest check ⇒ ⇒ ⇒, and the
/// availability over the window ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
pub async fn uptime_targets(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<UptimeQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let orgs = state.caller_orgs(&user.username)?;
    let targets: Vec<crate::service::uptime::UptimeTarget> = state
        .instance
        .uptime_targets()?
        .into_iter()
        .filter(|target| orgs.contains(&target.org_id))
        .collect();

    // **The children of each target** — the tree.
    let mut children_of: std::collections::HashMap<String, Vec<&crate::service::uptime::UptimeTarget>> =
        std::collections::HashMap::new();
    for target in &targets {
        if target.parent_id.is_empty() {
            continue;
        }
        children_of
            .entry(target.parent_id.clone())
            .or_default()
            .push(target);
    }

    // **The checks of each target** — a group's are its children's together.
    let mut checks_of: std::collections::HashMap<String, Vec<crate::service::uptime::UptimeCheck>> =
        std::collections::HashMap::new();
    for target in &targets {
        let checks = checks_in_window(&state, &target.id, &target.org_id, &query)?;
        checks_of.insert(target.id.clone(), checks);
    }

    // **The global** — the root of the trees: every monitored object, and
    // the summary of the summaries. Its numbers are the level's own, so the
    // page draws the same shape at every level.
    let mut global_checks: Vec<crate::service::uptime::UptimeCheck> = Vec::new();
    for target in &targets {
        if let Some(checks) = checks_of.get(&target.id) {
            global_checks.extend(checks.iter().cloned());
        }
    }
    let global_availability = crate::service::uptime::Availability::of(&global_checks);
    let global_state = {
        let mut states: Vec<String> = Vec::new();
        for target in &targets {
            let (state, _) = uptime_state_of(
                target,
                &children_of,
                &checks_of,
                state.config.uptime_interval_secs,
            );
            states.push(state.state);
        }
        crate::service::uptime::group_state(&states)
    };

    // **The ungrouped** — the targets that are in no group are a group of
    // their own (the page's first entry under the global, beside the groups
    // the reader made).
    let loose: Vec<&crate::service::uptime::UptimeTarget> = targets
        .iter()
        .filter(|target| target.parent_id.is_empty())
        .collect();
    let ungrouped = crate::service::uptime::UptimeTarget {
        id: "ungrouped".to_string(),
        name: "Ungrouped".to_string(),
        url: String::new(),
        created_at: chrono::Utc::now().naive_utc(),
        org_id: String::new(),
        monitor_type: crate::service::uptime::GROUP.to_string(),
        interval_secs: 0,
        timeout_secs: 0,
        max_retries: 0,
        retry_interval_secs: 0,
        rules: String::new(),
        tags: String::new(),
        parent_id: String::new(),
        description: String::new(),
        weight: 2000,
        settings: String::new(),
    };

    let mut out = Vec::new();
    for target in &targets {
        let (target_state, checks) = uptime_state_of(
            target,
            &children_of,
            &checks_of,
            state.config.uptime_interval_secs,
        );
        let availability = crate::service::uptime::Availability::over(&checks, window_of(&query));
        let windows = state.instance.uptime_maintenances().unwrap_or_default();
        let mut value = target_value(target, &windows);
        if let Some(object) = value.as_object_mut() {
            object.insert("availability".into(), serde_json::to_value(&availability).unwrap_or_default());
            // **The state of the server** ⇒ ⇒ (the worst of its addresses ⇒ ⇒ —
            // and which ones are down ⇒ ⇒) ⇒ ⇒. **A group is the worst of its
            // children** ⇒ ⇒ (Kuma's rule ⇒ ⇒).
            object.insert(
                "state".into(),
                serde_json::to_value(target_state).unwrap_or_default(),
            );
            object.insert("lastCheck".into(), checks.last().cloned().map(|check| serde_json::to_value(check).unwrap_or_default()).unwrap_or(serde_json::Value::Null));
            object.insert("checks".into(), serde_json::to_value(&checks).unwrap_or_default());
            // **The incidents** — derived from the checks, not stored.
            object.insert(
                "incidents".into(),
                serde_json::to_value(crate::service::uptime::incidents_of(&checks)).unwrap_or_default(),
            );
            // **The children** — the tree, as the page draws it.
            object.insert(
                "children".into(),
                serde_json::to_value(
                    children_of
                        .get(&target.id)
                        .map(|children| {
                            children
                                .iter()
                                .map(|child| serde_json::json!({ "id": child.id, "name": child.name }))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                )
                .unwrap_or_default(),
            );
        }
        out.push(value);
    }

    // **And the ungrouped** — the same shape as any other group, so the page
    // does not have to know about it.
    if !loose.is_empty() {
        let windows = state.instance.uptime_maintenances().unwrap_or_default();
        let mut checks: Vec<crate::service::uptime::UptimeCheck> = Vec::new();
        let mut states: Vec<String> = Vec::new();
        for target in &loose {
            let (state, target_checks) =
                uptime_state_of(target, &children_of, &checks_of, state.config.uptime_interval_secs);
            states.push(state.state);
            checks.extend(target_checks);
        }
        let mut value = target_value(&ungrouped, &windows);
        if let Some(object) = value.as_object_mut() {
            object.insert("state".into(), serde_json::json!({
                "state": crate::service::uptime::group_state(&states),
                "down": Vec::<String>::new(),
                "unknown": Vec::<String>::new(),
                "up": Vec::<String>::new(),
                "lastCheck": serde_json::Value::Null,
                "current": true,
            }));
            object.insert(
                "availability".into(),
                serde_json::to_value(crate::service::uptime::Availability::of(&checks)).unwrap_or_default(),
            );
            object.insert("checks".into(), serde_json::to_value(&checks).unwrap_or_default());
            object.insert(
                "incidents".into(),
                serde_json::to_value(crate::service::uptime::incidents_of(&checks)).unwrap_or_default(),
            );
            object.insert(
                "children".into(),
                serde_json::to_value(
                    loose
                        .iter()
                        .map(|child| serde_json::json!({ "id": child.id, "name": child.name }))
                        .collect::<Vec<_>>(),
                )
                .unwrap_or_default(),
            );
            // **It is not a row in the control plane** — it is what the page
            // makes of the targets that are in no group.
            object.insert("synthetic".into(), serde_json::json!(true));
        }
        out.push(value);
    }
    Ok(Json(serde_json::json!({
        "targets": out,
        // **The global** — the level every tree hangs from, and the summary
        // of the summaries.
        // (The checks are not sent again: the page has them already, one
        // list per target, and the global's bar is those lists together.)
        "global": serde_json::json!({
            "id": "*",
            "state": global_state,
            "availability": global_availability,
            "incidents": crate::service::uptime::incidents_of(&global_checks),
        }),
        // **The kinds we can really ask** — the page's list comes from here,
        // so it cannot promise a probe we do not have.
        "kinds": crate::service::uptime::probe_kinds(),
    })))
}

/// `POST /api/uptime/targets` — watch a server.
pub async fn add_uptime_target(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<TargetRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let url = request.url.trim().to_string();
    let kind = request
        .monitor_type
        .as_deref()
        .map(|kind| kind.trim().to_lowercase())
        .filter(|kind| !kind.is_empty())
        .unwrap_or_else(|| "http".to_string());
    // **A group has no address** — it holds other targets, and it is not
    // watched itself.
    if url.is_empty() && kind != crate::service::uptime::GROUP {
        return Err(ApiError::BadRequest("the target needs a URL".into()));
    }
    let name = request
        .name
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| url.clone());
    // **The org the target is born in** ⇒ ⇒ — the caller's org ⇒ ⇒ — and the
    // checks live in that org's folder ⇒ ⇒ ⇒.
    let orgs = state.caller_orgs(&user.username)?;
    let org = match request.org_id.as_deref() {
        Some(org_id) if orgs.iter().any(|org| org == org_id) => org_id.to_string(),
        Some(_) => return Err(ApiError::NotFound("no such org".into())),
        None => match orgs.into_iter().next() {
            Some(org) => org,
            None => {
                return Err(ApiError::BadRequest(
                    "you are not a member of any org".into(),
                ))
            }
        },
    };
    // **The group it goes under** — it must exist, and the tree must not
    // have a cycle in it (Kuma's rule).
    let parent_id = {
        let targets = state.instance.uptime_targets()?;
        check_parent(&targets, "", request.parent_id.as_deref().unwrap_or_default())?
    };

    let target = crate::service::uptime::UptimeTarget {
        id: uuid::Uuid::new_v4().to_string(),
        monitor_type: kind,
        interval_secs: request.interval_secs.unwrap_or(0).max(0),
        timeout_secs: request.timeout_secs.unwrap_or(0).max(0),
        max_retries: request.max_retries.unwrap_or(0).max(0),
        retry_interval_secs: request.retry_interval_secs.unwrap_or(0).max(0),
        // **The rules and the tags are one JSON text each** — the knobs are
        // Kuma's, and they travel as they are.
        rules: request
            .rules
            .as_ref()
            .map(|rules| rules.to_string())
            .unwrap_or_default(),
        tags: serde_json::to_string(&request.tags.unwrap_or_default()).unwrap_or_default(),
        // **The group it belongs to** — the tree.
        parent_id,
        description: request
            .description
            .as_deref()
            .map(|text| text.trim().to_string())
            .unwrap_or_default(),
        weight: request.weight.unwrap_or(2000),
        settings: request
            .settings
            .as_ref()
            .map(|settings| settings.to_string())
            .unwrap_or_default(),
        name,
        url,
        created_at: chrono::Utc::now().naive_utc(),
        org_id: org,
    };
    state.instance.add_uptime_target(&target)?;
    Ok(Json(serde_json::json!({ "target": target })))
}

/// **The body of an update** — the knobs of a monitor.
///
/// **The rules and the control are one text** (that column is one text), so
/// what the client sends is merged into what is there — and the control
/// (paused · the windows) is ours to apply.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetUpdate {
    /// The name a reader knows it by.
    #[serde(default)]
    pub name: Option<String>,
    /// The address that is asked.
    #[serde(default)]
    pub url: Option<String>,
    /// The kind of monitor.
    #[serde(default)]
    pub monitor_type: Option<String>,
    /// How often it is asked, in seconds.
    #[serde(default)]
    pub interval_secs: Option<i64>,
    /// How long one attempt may take, in seconds.
    #[serde(default)]
    pub timeout_secs: Option<i64>,
    /// How many times one round tries again.
    #[serde(default)]
    pub max_retries: Option<i64>,
    /// How long between two tries, in seconds.
    #[serde(default)]
    pub retry_interval_secs: Option<i64>,
    /// What counts as up — the rules, as one JSON object.
    #[serde(default)]
    pub rules: Option<serde_json::Value>,
    /// **The group it belongs to** — the tree: a target that holds other
    /// targets.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// The tags — the groups a reader filters by.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// **What the monitor says about itself.**
    #[serde(default)]
    pub description: Option<String>,
    /// **Where it sits in the list** — the smaller, the earlier.
    #[serde(default)]
    pub weight: Option<i64>,
    /// **The kind's own settings** — one JSON object.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
    /// **Pause it** — the monitor is not asked.
    #[serde(default)]
    pub paused: Option<bool>,
    /// **A window in which it is not judged** — in hours from now. Zero
    /// clears it.
    #[serde(default)]
    pub maintenance_hours: Option<f64>,
}

/// `PATCH /api/uptime/targets/{id}` — change a monitor.
pub async fn update_uptime_target(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(request): Json<TargetUpdate>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let mut target = may_see_target(&state, &user, &id)?;

    if let Some(name) = request.name.map(|name| name.trim().to_string()) {
        if !name.is_empty() {
            target.name = name;
        }
    }
    if let Some(url) = request.url.map(|url| url.trim().to_string()) {
        if !url.is_empty() {
            target.url = url;
        }
    }
    if let Some(kind) = request
        .monitor_type
        .as_deref()
        .map(|kind| kind.trim().to_lowercase())
        .filter(|kind| !kind.is_empty())
    {
        target.monitor_type = kind;
    }
    if let Some(interval) = request.interval_secs {
        target.interval_secs = interval.max(0);
    }
    if let Some(timeout) = request.timeout_secs {
        target.timeout_secs = timeout.max(0);
    }
    if let Some(retries) = request.max_retries {
        target.max_retries = retries.max(0);
    }
    if let Some(retry_interval) = request.retry_interval_secs {
        target.retry_interval_secs = retry_interval.max(0);
    }
    if let Some(tags) = request.tags {
        target.tags = serde_json::to_string(&tags).unwrap_or_default();
    }
    if let Some(description) = request.description {
        target.description = description.trim().to_string();
    }
    if let Some(weight) = request.weight {
        target.weight = weight;
    }
    if let Some(settings) = request.settings {
        target.settings = settings.to_string();
    }
    if request.parent_id.is_some() {
        let targets = state.instance.uptime_targets()?;
        target.parent_id = check_parent(&targets, &target.id, request.parent_id.as_deref().unwrap_or_default())?;
    }

    // **The rules and the control live in one text** — the knobs the client
    // sends are merged into what is there, so a change to one does not lose
    // the other.
    let mut blob: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&target.rules).unwrap_or_default();
    if let Some(rules) = request.rules.as_ref().and_then(|rules| rules.as_object()) {
        for (key, value) in rules {
            blob.insert(key.clone(), value.clone());
        }
    }
    if let Some(paused) = request.paused {
        blob.insert("paused".into(), serde_json::json!(paused));
    }
    if let Some(hours) = request.maintenance_hours {
        if hours <= 0.0 {
            // **The window is cleared.**
            blob.insert("maintenance".into(), serde_json::json!([]));
        } else {
            // **The window is opened by us** — the client's clock is not the
            // server's, and the window has to be in the server's time.
            let now = crate::service::db::now();
            let to = now
                + chrono::Duration::milliseconds((hours * 3_600_000.0).round() as i64);
            blob.insert(
                "maintenance".into(),
                serde_json::json!([{ "from": now, "to": to }]),
            );
        }
    }
    target.rules = serde_json::to_string(&serde_json::Value::Object(blob)).unwrap_or_default();

    // **The write is an upsert** — the row is what it is now.
    state.instance.add_uptime_target(&target)?;
    let windows = state.instance.uptime_maintenances().unwrap_or_default();
    Ok(Json(serde_json::json!({ "target": target_value(&target, &windows) })))
}

/// `DELETE /api/uptime/targets/{id}` — stop watching a server.
pub async fn remove_uptime_target(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let target = may_see_target(&state, &user, &id)?;
    let removed = state.instance.remove_uptime_target(&target.id)?;
    if !removed {
        return Err(ApiError::NotFound(format!("no target '{id}'")));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/uptime/targets/{id}` — one server, its checks and its addresses.
pub async fn uptime_target(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(query): Query<UptimeQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let target = may_see_target(&state, &user, &id)?;
    let checks = checks_in_window(&state, &target.id, &target.org_id, &query)?;

    // **The tree** — a group holds other targets, and its own page shows
    // theirs (a group is not watched itself).
    let all = state.instance.uptime_targets()?;
    let mut children_of: std::collections::HashMap<String, Vec<&crate::service::uptime::UptimeTarget>> =
        std::collections::HashMap::new();
    for other in &all {
        if other.parent_id.is_empty() {
            continue;
        }
        children_of
            .entry(other.parent_id.clone())
            .or_default()
            .push(other);
    }
    let mut checks_of: std::collections::HashMap<String, Vec<crate::service::uptime::UptimeCheck>> =
        std::collections::HashMap::new();
    for other in &all {
        let other_checks = checks_in_window(&state, &other.id, &other.org_id, &query)?;
        checks_of.insert(other.id.clone(), other_checks);
    }
    let (_, level_checks) = uptime_state_of(
        &target,
        &children_of,
        &checks_of,
        state.config.uptime_interval_secs,
    );

    // **The row of numbers** — Kuma's stats: this one, the average of the
    // day, the availability of the day and of the month.
    let now = crate::service::db::now();
    let day = (now - chrono::Duration::days(1)).and_utc().timestamp();
    let month = (now - chrono::Duration::days(30)).and_utc().timestamp();
    let day_checks = level_checks_since(&state, &target, &children_of, day);
    let month_checks = level_checks_since(&state, &target, &children_of, month);
    let latencies: Vec<i64> = day_checks
        .iter()
        .filter_map(|check| check.latency_ms.map(|ms| ms as i64))
        .collect();
    let stats = serde_json::json!({
        // **The newest one** — the checks come back newest first.
        "current": checks.first().map(|check| serde_json::json!({
            "status": check.status,
            "at": check.at,
            "latencyMs": check.latency_ms,
            "httpCode": check.http_code,
            "message": check.error,
        })),
        "averageLatencyMs": if latencies.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::json!(latencies.iter().sum::<i64>() / latencies.len() as i64)
        },
        "uptime24h": crate::service::uptime::Availability::over(
            &day_checks,
            Some((day, now.and_utc().timestamp())),
        )
        .percent,
        "uptime30d": crate::service::uptime::Availability::over(
            &month_checks,
            Some((month, now.and_utc().timestamp())),
        )
        .percent,
        "checks24h": day_checks.len(),
        "checks30d": month_checks.len(),
    });

    Ok(Json(serde_json::json!({
        "target": target,
        // **The level's checks** — a group's are its children's.
        "checks": level_checks,
        "availability": crate::service::uptime::Availability::over(&level_checks, window_of(&query)),
        // **The incidents** — derived from the checks, not stored.
        "incidents": crate::service::uptime::incidents_of(&level_checks),
        // **The row of numbers** — this one, the average of the day, the
        // availability of the day and of the month.
        "stats": stats,
        "endpoints": state.instance.uptime_endpoints(&id)?,
    })))
}

/// **The window** — in seconds, when the reader asked for one.
fn window_of(query: &UptimeQuery) -> Option<(i64, i64)> {
    let start = query.start_at? / 1000;
    let end = query.end_at? / 1000;
    Some((start, end))
}

/// **The checks of a level** — a group's are its children's together (a
/// group is not watched itself).
fn level_checks_since(
    state: &AppState,
    target: &crate::service::uptime::UptimeTarget,
    children_of: &std::collections::HashMap<String, Vec<&crate::service::uptime::UptimeTarget>>,
    since: i64,
) -> Vec<crate::service::uptime::UptimeCheck> {
    let children = children_of
        .get(&target.id)
        .map(|list| list.as_slice())
        .unwrap_or(&[]);
    if children.is_empty() {
        return state
            .storage
            .uptime_checks(&target.org_id, &target.id, since, 10_000)
            .unwrap_or_default();
    }
    let mut all = Vec::new();
    for child in children {
        all.extend(
            state
                .storage
                .uptime_checks(&child.org_id, &child.id, since, 10_000)
                .unwrap_or_default(),
        );
    }
    all
}

/// `GET /api/uptime/events` — **the changes**, across every target.
///
/// **The important beats** (Kuma's rule): a change down, and the change back
/// up. The beats in between are not events.
pub async fn uptime_events(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<UptimeQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let orgs = state.caller_orgs(&user.username)?;
    let targets = state.instance.uptime_targets()?;
    let limit = query.limit.unwrap_or(25).clamp(1, 500) as usize;

    let mut events: Vec<crate::service::uptime::Event> = Vec::new();
    for target in targets {
        if !orgs.contains(&target.org_id) {
            continue;
        }
        let checks = checks_in_window(&state, &target.id, &target.org_id, &query)?;
        events.extend(crate::service::uptime::events_of(&checks));
    }
    // **The newest first** — a reader wants the last thing that happened.
    events.sort_by_key(|event| std::cmp::Reverse(event.at));
    events.truncate(limit);

    // **The names** — the table says which target it was.
    let names: std::collections::HashMap<String, String> = state
        .instance
        .uptime_targets()?
        .into_iter()
        .map(|target| (target.id, target.name))
        .collect();
    let rows: Vec<serde_json::Value> = events
        .iter()
        .map(|event| {
            serde_json::json!({
                "targetId": event.target_id,
                "name": names.get(&event.target_id).cloned().unwrap_or_default(),
                "status": event.status,
                "at": event.at,
                "message": event.message,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({ "events": rows })))
}

/// `GET /api/uptime/maintenance` — **the windows**.
pub async fn uptime_maintenance(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = user;
    Ok(Json(serde_json::json!({
        "windows": state.instance.uptime_maintenances()?,
        "strategies": crate::service::uptime::STRATEGIES,
    })))
}

/// `GET /api/uptime/status-page` — **the status page's own settings**.
pub async fn uptime_status_page(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = user;
    let page = state.instance.uptime_status_page()?;
    Ok(Json(serde_json::json!({ "page": page })))
}

/// `POST /api/uptime/status-page` — **change the status page**.
pub async fn save_uptime_status_page(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut page): Json<crate::service::uptime::UptimeStatusPage>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = user;
    if page.id.trim().is_empty() {
        page.id = "status".to_string();
    }
    if page.slug.trim().is_empty() {
        page.slug = "status".to_string();
    }
    page.slug = page
        .slug
        .trim()
        .to_lowercase()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-' || *character == '_')
        .collect();
    if page.title.trim().is_empty() {
        page.title = "Status".to_string();
    }
    state.instance.save_uptime_status_page(&page)?;
    Ok(Json(serde_json::json!({ "page": page })))
}

/// `POST /api/uptime/maintenance` — **make a window, or change one**.
pub async fn save_uptime_maintenance(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut window): Json<crate::service::uptime::UptimeMaintenance>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = user;
    if window.id.trim().is_empty() {
        window.id = uuid::Uuid::new_v4().to_string();
    }
    if window.title.trim().is_empty() {
        return Err(ApiError::BadRequest("the window needs a name".into()));
    }
    if !crate::service::uptime::STRATEGIES.contains(&window.strategy.as_str()) {
        return Err(ApiError::BadRequest(
            "that is not a strategy we know".into(),
        ));
    }
    if window.created_at == chrono::NaiveDateTime::default() {
        window.created_at = crate::service::db::now();
    }
    state.instance.save_uptime_maintenance(&window)?;
    Ok(Json(serde_json::json!({ "window": window })))
}

/// `DELETE /api/uptime/maintenance/{id}` — **take a window away**.
pub async fn remove_uptime_maintenance(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let _ = user;
    state.instance.remove_uptime_maintenance(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/uptime/targets/{id}/check` — ask the server now, and record it.
pub async fn check_uptime(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let target = may_see_target(&state, &user, &id)?;

    let checker = crate::service::uptime::Checker::with_timeout(crate::service::uptime::timeout_of(
        &target,
        std::time::Duration::from_secs(state.config.uptime_timeout_secs.clamp(1, 60)),
    ));

    // The check is a blocking HTTP call: it happens on a thread that is allowed
    // to block, never on the request path.
    //
    // **The kind of monitor decides the probe** — a port is asked over TCP,
    // a name over DNS, and a page over HTTP.
    let kind = {
        let kind = target.monitor_type.trim();
        if kind.is_empty() {
            "http".to_string()
        } else {
            kind.to_string()
        }
    };
    let url = crate::service::uptime::address_for(&kind, &target.url);
    // **The rules are the target's own** — what counts as up is the
    // monitor's business, not the instance's.
    let ask = crate::service::uptime::UptimeAsk {
        target_id: target.id.clone(),
        url,
        org_id: target.org_id.clone(),
        rules: crate::service::uptime::Rules::of(&target),
        control: crate::service::uptime::Control::of(&target),
        kind,
        settings: crate::service::uptime::Settings::of(&target),
        maintenance: under_maintenance(
            &state.instance.uptime_maintenances().unwrap_or_default(),
            &target,
        )
        .then(|| "a maintenance window covers it".to_string()),
        max_retries: target.max_retries,
        retry_interval_secs: target.retry_interval_secs,
    };
    let rows = tokio::task::spawn_blocking(move || checker.record_round(&ask))
        .await
        .map_err(|err| ApiError::BadRequest(format!("the check failed: {err}")))?;

    // **The checks go to the data plane** — with the events, not in the
    // control plane's SQLite. The round's rows go together: the tries before
    // the last one are pending.
    state.storage.write_uptime_checks(&rows)?;
    let Some(check) = rows.last().cloned() else {
        return Err(ApiError::BadRequest("the round wrote no row".into()));
    };

    Ok(Json(serde_json::json!({
        "check": check,
        "availability": crate::service::uptime::Availability::of(std::slice::from_ref(&check)),
    })))
}

/// The body of an endpoint to watch.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointRequest {
    /// The URL to watch.
    pub url: String,
}

/// The query of the endpoint endpoints.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointQuery {
    /// The URL to stop watching.
    pub url: String,
}

/// `GET /api/uptime/targets/{id}/endpoints` — the other addresses of a server.
pub async fn uptime_endpoints(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    may_see_target(&state, &user, &id)?;
    Ok(Json(serde_json::json!({
        "endpoints": state.instance.uptime_endpoints(&id)?,
    })))
}

/// `POST /api/uptime/targets/{id}/endpoints` — watch another address.
pub async fn add_uptime_endpoint(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(request): Json<EndpointRequest>,
) -> Result<StatusCode, ApiError> {
    may_see_target(&state, &user, &id)?;
    let url = request.url.trim();
    if url.is_empty() {
        return Err(ApiError::BadRequest("the endpoint needs a URL".into()));
    }
    state
        .instance
        .add_uptime_endpoint(&id, url)
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/uptime/targets/{id}/endpoints` — stop watching an address.
pub async fn remove_uptime_endpoint(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(query): Query<EndpointQuery>,
) -> Result<StatusCode, ApiError> {
    may_see_target(&state, &user, &id)?;
    let removed = state
        .instance
        .remove_uptime_endpoint(&id, query.url.trim())
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    if !removed {
        return Err(ApiError::NotFound("no such endpoint".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// **A target the caller may see** — the caller's orgs only.
///
/// **A target that is not there is a 404** ⇒ ⇒ — the same answer as one that
/// belongs to somebody else ⇒ ⇒ ⇒ (the existence is not leaked) ⇒ ⇒ ⇒.
fn may_see_target(
    state: &AppState,
    user: &AuthUser,
    id: &str,
) -> Result<crate::service::uptime::UptimeTarget, ApiError> {
    let target = state
        .instance
        .uptime_targets()?
        .into_iter()
        .find(|target| target.id == id)
        .ok_or_else(|| ApiError::NotFound(format!("no target '{id}'")))?;
    let orgs = state.caller_orgs(&user.username)?;
    if !orgs.contains(&target.org_id) {
        return Err(ApiError::NotFound(format!("no target '{id}'")));
    }
    Ok(target)
}

/// The checks of a target inside the window that was asked for.
fn checks_in_window(
    state: &AppState,
    target_id: &str,
    org_id: &str,
    query: &UptimeQuery,
) -> Result<Vec<crate::service::uptime::UptimeCheck>, ApiError> {
    let limit = query.limit.unwrap_or(10_000).clamp(1, 10_000);
    let since = query.start_at.unwrap_or(0) / 1000;
    // **The checks live in the data plane** — with the events, not in the
    // control plane's SQLite.
    let checks = state
        .storage
        .uptime_checks(org_id, target_id, since, limit)
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    Ok(match query.end_at {
        Some(end) => {
            let end = end / 1000;
            checks
                .into_iter()
                .filter(|check| check.at.and_utc().timestamp() <= end)
                .collect()
        }
        None => checks,
    })
}

// --------------------------------------------------------------------------------------
// The cache
// --------------------------------------------------------------------------------------

/// `GET /api/cache` — how much the report cache holds.
pub async fn cache_stats(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let entries = state.instance.cache_len()?;
    Ok(Json(serde_json::json!({ "entries": entries })))
}

/// `DELETE /api/cache` — empty the report cache.
pub async fn purge_cache(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.instance.cache_purge()?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}
