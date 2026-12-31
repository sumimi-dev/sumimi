//! **The searches a reader kept** — the name, the query and the favourites.
//!
//! ⇒ ⇒ **One list per org** ⇒ ⇒ — and it lives in the instance's settings ⇒
//! ⇒ ⇒ (not in a new table ⇒ ⇒ ⇒) ⇒ ⇒ ⇒. ⇒ ⇒ **The same name is the same
//! search** ⇒ ⇒ — it is kept, not doubled ⇒ ⇒ ⇒. ⇒ ⇒ **The favourites come
//! first** ⇒ ⇒ — they are the ones the reader wants to see ⇒ ⇒ ⇒.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use sumimi::service::api::AppState;
use sumimi::service::config::{Config, Paths};
use sumimi::service::pool::Db;

/// **The writer stops when the test ends** — **even when it panics**.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// **A directory of this test's own** — the tests run in parallel, and the
/// process id alone is not unique enough: two of them would share a path, and
/// one would delete the other's files while it was open.
fn temp_dir(name: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-otel-saved-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **The instance and the app** — the router, and the token to ask it with.
fn app(name: &str) -> (axum::Router, String, std::sync::Arc<sumimi::service::instance::SqliteInstance>) {
    let dir = temp_dir(name);
    let path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(Db::open(&path, "256MB").unwrap());

    let mut config = Config::from_env_and_flags(
        Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();

    let (writer, _handle) =
        sumimi::service::writer::Writer::spawn(db.clone(), std::time::Duration::from_millis(200), 1000);
    let _guard = WriterGuard(writer.clone());
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin").unwrap();

    let state = AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();
    (app, token, instance)
}

/// **Ask the endpoint** — and read the answer.
async fn ask(
    app: &axum::Router,
    token: &str,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
) -> (StatusCode, serde_json::Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    let request = match body {
        Some(value) => builder
            .header("content-type", "application/json")
            .body(Body::from(value.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let answer = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, answer)
}

/// **The names of the searches**, in the order they come back.
fn names(answer: &serde_json::Value) -> Vec<String> {
    answer["searches"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|row| row["name"].as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_can_be_kept_and_forgotten() {
    let (app, token, instance) = app("keep");

    // **Nothing is kept yet** ⇒ ⇒.
    let (status, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&answer).len(), 0, "the list is empty");

    // **Keep one** ⇒ ⇒ — and it comes back with its name and its query ⇒
    // ⇒ ⇒.
    let (status, answer) = ask(
        &app,
        &token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({
            "name": "the checkout",
            "query": "q=checkout&filter=http.status_code>=500",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&answer), vec!["the checkout"], "the one search");
    assert_eq!(
        answer["searches"][0]["query"],
        serde_json::json!("q=checkout&filter=http.status_code>=500"),
        "and the query is as it was given"
    );

    // **And it is really kept** ⇒ ⇒ — the next read says the same ⇒ ⇒ ⇒.
    let (_, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(names(&answer), vec!["the checkout"], "it is still there");

    // **Forget it** ⇒ ⇒ — and the list is empty again ⇒ ⇒ ⇒.
    let (status, answer) = ask(
        &app,
        &token,
        "DELETE",
        "/api/otel/saved-searches?name=the%20checkout",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&answer).len(), 0, "it is gone");
    let (_, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(names(&answer).len(), 0, "and it stays gone");

    let _ = instance;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_name_is_the_same_search() {
    let (app, token, _instance) = app("same");

    // **Keep one** ⇒ ⇒.
    ask(
        &app,
        &token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({"name": "the checkout", "query": "q=first"})),
    )
    .await;
    // **And keep it again with another query** ⇒ ⇒ — it is the same search
    // ⇒ ⇒ ⇒ (the name is what says so) ⇒ ⇒ ⇒.
    let (_, answer) = ask(
        &app,
        &token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({"name": "the checkout", "query": "q=second"})),
    )
    .await;
    assert_eq!(names(&answer).len(), 1, "there is one search, not two");
    assert_eq!(
        answer["searches"][0]["query"],
        serde_json::json!("q=second"),
        "and it is the one that came last"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_favourites_come_first() {
    let (app, token, _instance) = app("favourites");

    // **Three searches** ⇒ ⇒ — and one of them is a favourite ⇒ ⇒ ⇒.
    for (name, favorite) in [("the alpha", false), ("the beta", true), ("the gamma", false)] {
        ask(
            &app,
            &token,
            "POST",
            "/api/otel/saved-searches",
            Some(serde_json::json!({"name": name, "query": format!("q={name}"), "favorite": favorite})),
        )
        .await;
    }
    let (_, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    let names = names(&answer);
    assert_eq!(names.len(), 3, "the three searches");
    assert_eq!(names[0], "the beta", "the favourite is first");
    // **And the rest are in their name's order** ⇒ ⇒ — so the list does not
    // jump about when one of them is marked ⇒ ⇒ ⇒.
    assert_eq!(names[1], "the alpha", "and the rest are in order");
    assert_eq!(names[2], "the gamma", "and the rest are in order");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_without_a_name_is_refused() {
    let (app, token, _instance) = app("noname");

    // **A search with no name** ⇒ ⇒ — it is nothing to keep ⇒ ⇒ ⇒.
    let (status, _) = ask(
        &app,
        &token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({"name": "   ", "query": "q=checkout"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the name is asked for");
    let (_, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(names(&answer).len(), 0, "and nothing was kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_orgs_searches_are_not_anothers() {
    let (app, token, instance) = app("orgs");

    // **The first org keeps one** ⇒ ⇒.
    ask(
        &app,
        &token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({"name": "the checkout", "query": "q=checkout"})),
    )
    .await;

    // **Another org** ⇒ ⇒ — its own team, its own reader ⇒ ⇒ ⇒.
    let team = instance.create_team("the other").unwrap();
    instance.set_password("the-other-reader", "hash").unwrap();
    instance
        .add_member(&team.id, "the-other-reader", "team-owner")
        .unwrap();
    let other_token =
        sumimi::service::auth::issue_token("test-secret", "user-2", "the-other-reader", "admin")
            .unwrap();

    // **Its list is its own** ⇒ ⇒ — the first org's search is not in it ⇒
    // ⇒ ⇒.
    let (_, answer) = ask(&app, &other_token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(names(&answer).len(), 0, "the other org keeps nothing yet");

    // **And what it keeps, it keeps for itself** ⇒ ⇒.
    ask(
        &app,
        &other_token,
        "POST",
        "/api/otel/saved-searches",
        Some(serde_json::json!({"name": "the other one", "query": "q=other"})),
    )
    .await;
    let (_, answer) = ask(&app, &token, "GET", "/api/otel/saved-searches", None).await;
    assert_eq!(
        names(&answer),
        vec!["the checkout"],
        "the first org still has only its own"
    );
}
