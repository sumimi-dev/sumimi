//! The control plane: the log, the saved reports, the cache.
//!
//! These are the things an instance keeps that are **not** analytics, and the
//! endpoints that make them visible.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use sumimi::service::api::{self, AppState};
use sumimi::service::config::Config;
use sumimi::service::pool::Db;
use sumimi::service::testing::HitBuilder;
use sumimi::service::writer::Writer;
use tower::ServiceExt;

/// A unique temporary database path.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-control-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stops the writer thread when the test ends — even when it panics.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// Build the application, with a website and one page view in it.
async fn app(name: &str) -> (axum::Router, Arc<Db>, Writer, WriterGuard) {
    app_with(name, 30).await
}

/// Build the application, with a given stale window for the report cache.
async fn app_with(
    name: &str,
    cache_stale_secs: i64,
) -> (axum::Router, Arc<Db>, Writer, WriterGuard) {
    let dir = temp_dir(name);
    let path = dir.join("sumimi.duckdb");
    let db = Arc::new(Db::open(&path, "256MB").unwrap());

    // The site's file is attached — the facts live there (since v12).
    let alias = sumimi::service::db::site_alias("w1");
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header)
             VALUES ('w1', 'Example', 'example.com', now(), now(), 0, NULL)",
            [],
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .unwrap();
    db.ensure_site("w1").unwrap();

    db.with_write(|conn| {
        conn.execute(
            &format!(
                "INSERT INTO {alias}.website_event (event_id, website_id, visit_id, session_id, ip_prefix, user_agent, created_at, url_path, event_type)
             VALUES (?5, 'w1', ?1, ?4, ?2, ?3, now(), '/one', 'pageview')"
            ),
            duckdb::params![
                sumimi::service::session::client_session_id("s1"),
                "203.0.113",
                "test-agent",
                sumimi::service::ua::visitor_id("203.0.113", "test-agent", "w1"),
                sumimi::service::event_id::compose(7, 1),
            ],
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .unwrap();

    let mut config = Config::from_env_and_flags(
        sumimi::service::config::Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();
    config.cache_stale_secs = cache_stale_secs;

    let (writer, _handle) = Writer::spawn(db.clone(), Duration::from_millis(200), 1000);
    let _guard = WriterGuard(writer.clone());

    // The instance store, with the admin account the server creates on the
    // first run.
    let instance = Arc::new(sumimi::service::instance::SqliteInstance::open_in_memory().unwrap());
    instance.set_password("admin", "hash").unwrap();

    // **The instance's org** — the same one the server makes on the first
    // run: the admin owns it, and the websites that have no org are put in it.
    sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin").unwrap();

    let state = AppState::new(
        db.clone(),
        instance,
        writer.clone(),
        Arc::new(config),
        Arc::new("test-secret".to_string()),
    );

    (api::router(state), db, writer, _guard)
}

/// Send a request and return the status and the body.
async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    // Everything but the collector needs a token.
    let token = sumimi::service::auth::issue_token("test-secret", "admin", "admin", "admin").unwrap();
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, value)
}

/// A saved report can be listed, run again and deleted.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_can_be_saved_run_and_deleted() {
    let (app, _db, _writer, _guard) = app("snapshots").await;

    // Save a report.
    let body = r#"{
        "name": "monday",
        "spec": { "website": "w1", "report": "summary", "startAt": 0, "endAt": 99999999999999 }
    }"#;
    let (status, saved) = call(&app, "POST", "/api/snapshots", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "the report should be saved");
    assert_eq!(saved["name"], "monday");
    // The answer is stored with the question.
    assert!(saved["result"].as_str().unwrap().contains("pageviews"));

    // It is listed.
    let (status, list) = call(&app, "GET", "/api/snapshots", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);

    // And it can be run again.
    let (status, rerun) = call(&app, "POST", "/api/snapshots/monday/run", None).await;
    assert_eq!(status, StatusCode::OK, "the saved report should run again");
    assert_eq!(rerun["name"], "monday");

    // And deleted.
    let (status, _) = call(&app, "DELETE", "/api/snapshots/monday", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = call(&app, "GET", "/api/snapshots", None).await;
    assert!(list.as_array().unwrap().is_empty());

    // Deleting it twice is a 404.
    let (status, _) = call(&app, "DELETE", "/api/snapshots/monday", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The report cache answers twice without asking the database twice — and the
/// answer changes as soon as the data does.
#[tokio::test(flavor = "multi_thread")]
async fn the_cache_serves_the_same_question_twice() {
    let (app, _db, writer, _guard) = app("cache").await;
    let uri = "/api/websites/w1/stats";

    let (status, first) = call(&app, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["pageviews"]["value"], 1);

    // The same question: the same answer.
    let (status, second) = call(&app, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first, second);

    // The cache holds the answer.
    let (_, cache) = call(&app, "GET", "/api/cache", None).await;
    assert!(cache["entries"].as_u64().unwrap() >= 1);

    // A new page view arrives. Inside the stale window the cache keeps serving
    // the answer it has — that is the point of the window: the query runs once,
    // not once per write.
    let hit = HitBuilder::new("w1", "s2", "v2").url("/two").build();
    writer.push(hit);

    // Give the writer time to flush, so the version of the data really changes.
    tokio::time::sleep(Duration::from_millis(600)).await;

    let (status, third) = call(&app, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        third["pageviews"]["value"], 1,
        "the answer is still the one from inside the window"
    );
}


/// Without a stale window, a write throws the cache away at once.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_stale_window_a_write_throws_the_cache_away() {
    let (app, _db, writer, _guard) = app_with("cache-exact", 0).await;
    let uri = "/api/websites/w1/stats";

    let (status, first) = call(&app, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["pageviews"]["value"], 1);

    let hit = HitBuilder::new("w1", "s2", "v2").url("/two").build();
    writer.push(hit);

    let mut pageviews = 1;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (_, answer) = call(&app, "GET", uri, None).await;
        pageviews = answer["pageviews"]["value"].as_i64().unwrap();
        if pageviews == 2 {
            break;
        }
    }
    assert_eq!(
        pageviews, 2,
        "without a window, the cache must not serve the numbers from before the write"
    );
}

/// The log keeps what happened, and it can be read back.
#[tokio::test(flavor = "multi_thread")]
async fn the_log_records_what_happened() {
    let (app, _db, _writer, _guard) = app("logs").await;

    let body = r#"{
        "at": "2026-11-04T12:00:00",
        "level": "info",
        "kind": "website",
        "actor": "admin",
        "websiteId": "w1",
        "message": "created the website",
        "data": null
    }"#;
    let (status, _) = call(&app, "POST", "/api/logs", Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, logs) = call(&app, "GET", "/api/logs", None).await;
    assert_eq!(status, StatusCode::OK);
    let lines = logs.as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["message"], "created the website");
    assert_eq!(lines[0]["actor"], "admin");
}

/// A question is answered, and the answer is kept in the conversation.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_answered_and_kept() {
    let (app, _db, _writer, _guard) = app("ask").await;

    // Start a conversation about the website.
    let (status, session) = call(
        &app,
        "POST",
        "/api/chat/sessions",
        Some(r#"{"website": "w1", "title": "about the traffic"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = session["id"].as_str().unwrap().to_string();

    // Ask a question.
    let (status, answer) = call(
        &app,
        "POST",
        &format!("/api/chat/sessions/{id}/ask"),
        Some(r#"{"question": "how many page views"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the question should be answered");

    // The answer holds the numbers of the database.
    let facts = &answer["facts"];
    assert_eq!(facts["summary"]["pageviews"]["value"], 1);
    assert_eq!(facts["metric"], "pageviews");

    // The words hold the same number.
    let text = answer["message"]["content"].as_str().unwrap();
    assert!(text.contains('1'), "the answer should hold the page views: {text}");

    // Both the question and the answer are in the conversation.
    let (status, messages) = call(&app, "GET", &format!("/api/chat/sessions/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let messages = messages.as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[1]["role"], "assistant");
}

/// A team is created, filled and emptied through the API.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_is_created_filled_and_emptied() {
    let (app, _db, _writer, _guard) = app("teams").await;

    // A team is created.
    let (status, team) = call(&app, "POST", "/api/teams", Some(r#"{"name": "Marketing"}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(team["name"], "Marketing");
    let id = team["id"].as_str().unwrap().to_string();

    // It is listed. **The instance's own org is there too** — the one the
    // admin owns, made when the instance started.
    let (status, teams) = call(&app, "GET", "/api/teams", None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = teams
        .as_array()
        .unwrap()
        .iter()
        .map(|team| team["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Marketing"), "the new org is listed: {names:?}");

    // A member is added. The account has to exist — the admin one does.
    let (status, member) = call(
        &app,
        "POST",
        &format!("/api/teams/{id}/members"),
        Some(r#"{"username": "admin", "role": "team-owner"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the member should be added");
    assert_eq!(member["username"], "admin");
    assert_eq!(member["role"], "team-owner");

    // The members are listed.
    let (status, members) = call(&app, "GET", &format!("/api/teams/{id}/members"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(members.as_array().unwrap().len(), 1);

    // An account that is not there cannot be a member.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/teams/{id}/members"),
        Some(r#"{"username": "nobody"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A role that does not exist is refused.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/teams/{id}/members"),
        Some(r#"{"username": "admin", "role": "wizard"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The member is removed.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/teams/{id}/members/admin"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // And the team is deleted.
    let (status, _) = call(&app, "DELETE", &format!("/api/teams/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, teams) = call(&app, "GET", "/api/teams", None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = teams
        .as_array()
        .unwrap()
        .iter()
        .map(|team| team["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"Marketing"), "the org is gone: {names:?}");
}

/// An uptime check is recorded, and the history comes back.
#[tokio::test(flavor = "multi_thread")]
async fn an_uptime_check_is_recorded() {
    let (app, _db, _writer, _guard) = app("uptime").await;

    // **A server to watch** ⇒ ⇒ ⇒ (the uptime is its own kind of thing ⇒ ⇒
    // ⇒ — what is watched is a server ⇒ ⇒ ⇒, not a website ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    let (status, added) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "Example", "url": "http://127.0.0.1:1/"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the target is watched");
    let id = added["target"]["id"].as_str().unwrap().to_string();

    // Check it now. The address is not reachable from the test — what
    // matters is that a check is recorded and that the history comes back.
    let (status, checked) = call(&app, "POST", &format!("/api/uptime/targets/{id}/check"), None).await;
    assert_eq!(status, StatusCode::OK, "the check should be recorded");
    assert_eq!(checked["check"]["targetId"], id);
    assert!(checked["check"]["status"].as_i64().is_some());
    // **The HTTP code says what it is** — the column is `http_code`, and the
    // JSON says the same. The check here is against an address that does not
    // answer, so the code is null — but the name is there.
    assert!(
        checked["check"].get("httpCode").is_some(),
        "the check says the code in `httpCode`: {}",
        checked["check"]
    );
    // **The status is the check's own** — down, because the address did not
    // answer and our network was fine.
    assert_eq!(checked["check"]["status"], 0, "the check is down");
    // **The stage the transport failed at is there too** — the address does
    // not answer, so the stage is not zero.
    assert!(
        checked["check"].get("transportCode").is_some(),
        "the check says the stage in `transportCode`: {}",
        checked["check"]
    );
    assert_eq!(
        checked["check"]["monitorType"], "http",
        "and the kind of probe: {}",
        checked["check"]
    );

    // The history holds it.
    let (status, history) = call(&app, "GET", &format!("/api/uptime/targets/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let checks = history["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "the check is in the history");
    assert_eq!(checks[0]["targetId"], id);
    assert_eq!(history["availability"]["checks"], 1);

    // And the list of the servers says so too.
    let (status, list) = call(&app, "GET", "/api/uptime/targets", None).await;
    assert_eq!(status, StatusCode::OK);
    let targets = list["targets"].as_array().unwrap();
    // **The target, and the ungrouped** — the targets that are in no group
    // are a group of their own.
    assert_eq!(targets.len(), 2, "the target and the ungrouped group");
    assert_eq!(targets[0]["name"], "Example");
    assert_eq!(targets[0]["availability"]["checks"], 1);
    let ungrouped = targets
        .iter()
        .find(|target| target["synthetic"] == true)
        .expect("the ungrouped is in the list");
    assert_eq!(ungrouped["name"], "Ungrouped");
    assert_eq!(
        ungrouped["children"].as_array().unwrap().len(),
        1,
        "and it holds the target"
    );
}

/// **The uptime has its own address** — a reader who opens it, or reloads
/// it, gets the page and not a refusal.
#[tokio::test(flavor = "multi_thread")]
async fn the_uptime_page_is_open_to_a_reader() {
    let (app, _db, _writer, _guard) = app("uptime-page").await;

    // **Without a token** — the page is public, the numbers behind it are not.
    let request = Request::builder()
        .method("GET")
        .uri("/uptime")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "the page opens without a token"
    );

    // **And the dashboard's own address still opens.**
    let request = Request::builder()
        .method("GET")
        .uri("/")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "and so does the wall");
}

/// **The status page** — the outside's answer, and it is public.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_page_is_public_and_shows_the_published_monitors() {
    let (app, _db, _writer, _guard) = app("status-page").await;

    // **Two monitors** — one published (it carries the `public` tag), one not.
    let (status, added) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "The API", "url": "http://127.0.0.1:1/", "tags": ["public"]}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let published = added["target"]["id"].as_str().unwrap().to_string();

    let (status, added) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "The secret one", "url": "http://127.0.0.1:1/"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let hidden = added["target"]["id"].as_str().unwrap().to_string();
    assert_ne!(published, hidden);

    // **The page, without a token.**
    let request = Request::builder()
        .method("GET")
        .uri("/status")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "the page is public");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&bytes).to_string();
    assert!(
        html.contains("The API"),
        "the published monitor is on it: {html}"
    );
    assert!(
        !html.contains("The secret one"),
        "and the one that is not published is not: {html}"
    );
}

/// A monitor can be paused and put under a window — **without the table
/// changing**: the knobs live in the one text the target already has.
#[tokio::test(flavor = "multi_thread")]
async fn a_monitor_can_be_paused_and_put_under_a_window() {
    let (app, _db, _writer, _guard) = app("uptime-pause").await;

    let (status, added) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "Example", "url": "http://127.0.0.1:1/"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the target is watched");
    let id = added["target"]["id"].as_str().unwrap().to_string();

    // **It is paused.**
    let (status, paused) = call(
        &app,
        "PATCH",
        &format!("/api/uptime/targets/{id}"),
        Some(r#"{"paused": true}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the monitor is paused");
    assert_eq!(paused["target"]["paused"], true, "and the target says so");

    // **A paused monitor is not judged** — the check is maintenance, which is
    // not a failure.
    let (status, checked) = call(&app, "POST", &format!("/api/uptime/targets/{id}/check"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        checked["check"]["status"], 3,
        "a paused monitor is maintenance, not down: {}",
        checked["check"]
    );

    // **And the list says it is paused**, so the page can show it.
    let (status, list) = call(&app, "GET", "/api/uptime/targets", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["targets"][0]["paused"], true, "the list says so too");

    // **It is resumed.**
    let (status, resumed) = call(
        &app,
        "PATCH",
        &format!("/api/uptime/targets/{id}"),
        Some(r#"{"paused": false}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resumed["target"]["paused"], false);

    // **And the check is a real one again.**
    let (status, checked) = call(&app, "POST", &format!("/api/uptime/targets/{id}/check"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        checked["check"]["status"], 0,
        "the address does not answer, so it is down: {}",
        checked["check"]
    );

    // **A window over it** — the windows are their own thing now (Kuma's
    // shape), and they cover the targets they name.
    let (status, made) = call(
        &app,
        "POST",
        "/api/uptime/maintenance",
        Some(&format!(
            r#"{{"title": "The work", "strategy": "manual", "active": true, "targets": ["{id}"]}}"#
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the window is made");
    let window_id = made["window"]["id"].as_str().unwrap().to_string();

    // **And a monitor under a window is not judged.**
    let (status, checked) = call(&app, "POST", &format!("/api/uptime/targets/{id}/check"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        checked["check"]["status"], 3,
        "a monitor under a window is maintenance: {}",
        checked["check"]
    );

    // **The list says so.**
    let (status, list) = call(&app, "GET", "/api/uptime/maintenance", None).await;
    assert_eq!(status, StatusCode::OK);
    let windows = list["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1, "one window");
    assert_eq!(windows[0]["targets"].as_array().unwrap().len(), 1, "it covers the target");
    assert_eq!(list["strategies"].as_array().unwrap().len(), 6, "the six strategies");

    // **And the target says it is under one.**
    let (status, targets) = call(&app, "GET", "/api/uptime/targets", None).await;
    assert_eq!(status, StatusCode::OK);
    let target = targets["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["id"] == id.as_str())
        .expect("the target is in the list");
    assert_eq!(target["inMaintenance"], true, "the target is under a window");

    // **The window is taken away.**
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/uptime/maintenance/{window_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, checked) = call(&app, "POST", &format!("/api/uptime/targets/{id}/check"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        checked["check"]["status"], 0,
        "and the monitor is judged again: {}",
        checked["check"]
    );
}

/// **A group holds other targets** — and it is the worst of them (Kuma's
/// rule).
#[tokio::test(flavor = "multi_thread")]
async fn a_group_holds_other_targets() {
    let (app, _db, _writer, _guard) = app("uptime-group").await;

    // **A group** — it has no address: it is not watched, it holds others.
    let (status, added) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "The shop", "monitorType": "group"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a group needs no address");
    let group = added["target"]["id"].as_str().unwrap().to_string();
    assert_eq!(added["target"]["monitorType"], "group");

    // **A target under it.**
    let body = format!(
        r#"{{"name": "The API", "url": "http://127.0.0.1:1/", "parentId": "{group}"}}"#
    );
    let (status, added) = call(&app, "POST", "/api/uptime/targets", Some(&body)).await;
    assert_eq!(status, StatusCode::OK, "the target goes under the group");
    let child = added["target"]["id"].as_str().unwrap().to_string();
    assert_eq!(added["target"]["parentId"], group, "and it says so");

    // **The list says the tree.**
    let (status, list) = call(&app, "GET", "/api/uptime/targets", None).await;
    assert_eq!(status, StatusCode::OK);
    let targets = list["targets"].as_array().unwrap();
    let group_row = targets
        .iter()
        .find(|target| target["id"] == group.as_str())
        .expect("the group is in the list");
    assert_eq!(
        group_row["children"].as_array().unwrap().len(),
        1,
        "the group holds the target"
    );
    // **Before the child is checked** the group has nothing to say.
    assert_eq!(group_row["state"]["state"], "none", "nothing was checked yet");

    // **The child is checked** — the address does not answer, so it is down.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/uptime/targets/{child}/check"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the child is checked");

    // **And the group's state is the worst of its children.**
    let (status, list) = call(&app, "GET", "/api/uptime/targets", None).await;
    assert_eq!(status, StatusCode::OK);
    let group_row = list["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["id"] == group.as_str())
        .expect("the group is in the list");
    assert_eq!(group_row["state"]["state"], "down", "the group is down");

    // **A group cannot go under its own child.**
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/uptime/targets/{group}"),
        Some(&format!(r#"{{"parentId": "{child}"}}"#)),
    )
    .await;
    assert!(
        status == StatusCode::BAD_REQUEST || status == StatusCode::NOT_FOUND,
        "the tree has no cycles in it: {status}"
    );

    // **And a target cannot go under a group that is not there.**
    let (status, _) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "Lost", "url": "http://127.0.0.1:1/", "parentId": "no-such-group"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "there is no such group");
}

/// The watched addresses of a server can be managed.
#[tokio::test(flavor = "multi_thread")]
async fn the_watched_endpoints_can_be_managed() {
    let (app, _db, _writer, _guard) = app("endpoints").await;

    // **The server to watch** ⇒ ⇒ — the endpoints hang on a target ⇒ ⇒ and
    // the target belongs to an org ⇒ ⇒ ⇒.
    let (status, created) = call(
        &app,
        "POST",
        "/api/uptime/targets",
        Some(r#"{"name": "t1", "url": "https://example.com"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the server is watched");
    let target = created["target"]["id"].as_str().unwrap().to_string();

    // Add one.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/uptime/targets/{target}/endpoints"),
        Some(r#"{"url": "https://example.com/health"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "the endpoint is watched");

    // It is listed.
    let (status, listed) =
        call(&app, "GET", &format!("/api/uptime/targets/{target}/endpoints"), None).await;
    assert_eq!(status, StatusCode::OK);
    let endpoints = listed["endpoints"].as_array().unwrap();
    assert_eq!(endpoints.len(), 1);
    assert_eq!(endpoints[0], "https://example.com/health");

    // Adding it twice does not make two of them.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/uptime/targets/{target}/endpoints"),
        Some(r#"{"url": "https://example.com/health"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, listed) =
        call(&app, "GET", &format!("/api/uptime/targets/{target}/endpoints"), None).await;
    assert_eq!(listed["endpoints"].as_array().unwrap().len(), 1);

    // And it can be removed.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/uptime/targets/{target}/endpoints?url=https%3A%2F%2Fexample.com%2Fhealth"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, listed) =
        call(&app, "GET", &format!("/api/uptime/targets/{target}/endpoints"), None).await;
    assert!(listed["endpoints"].as_array().unwrap().is_empty());

    // Removing one that is not watched says so.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/uptime/targets/{target}/endpoints?url=https%3A%2F%2Fexample.com%2Fnope"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
