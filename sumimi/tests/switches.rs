//! The switches — the site's own setting over the instance's default.
//!
//! **A switch is tri-state**: absent (the instance's default), on, off. The
//! site says which, and the collection path obeys it.

use axum::body::Body;
use axum::http::Request;
use sumimi::service::api::{self, AppState};
use sumimi::service::config::Config;
use sumimi::service::pool::Db;
use sumimi::service::writer::Writer;
use tower::ServiceExt;

/// A unique temporary database path.
fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-switches-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// Stops the writer thread when the test ends — **even when it panics**.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// The application, with one website — **and the settings it carries**.
fn app(
    name: &str,
    settings: &str,
    tweak: impl FnOnce(&mut Config),
) -> (axum::Router, std::sync::Arc<Db>, WriterGuard) {
    let path = temp_db(name);
    let db = std::sync::Arc::new(Db::open(&path, "256MB").unwrap());
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header, settings)
             VALUES ('website-1', 'Example', 'example.com', now(), now(), 0, NULL, ?)",
            [settings],
        )?;
        Ok(())
    })
    .unwrap();
    db.ensure_site("website-1").unwrap();

    let mut config = Config::from_env_and_flags(
        sumimi::service::config::Paths::new(
            Some(path.clone().parent().unwrap().to_path_buf()),
            Some(path.clone()),
            "duckdb",
        ),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();
    tweak(&mut config);

    let (writer, _handle) = Writer::spawn_with(
        db.clone(),
        std::time::Duration::from_millis(200),
        64,
        100,
    );
    let guard = WriterGuard(writer.clone());
    // **The instance's org** — the same one the server makes on
    // the first run: the admin owns it, and the websites that have no
    // org are put in it.
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    sumimi::service::server::ensure_default_org(
        db.as_ref(),
        instance.as_ref(),
        "admin",
    )
    .unwrap();

    let state = AppState::new(
        db.clone(),
        instance.clone(),
        writer,
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    (api::router(state), db, guard)
}

/// Wait until the writer has written what it was given.
async fn written(db: &Db, sql: &str) -> i64 {
    for _ in 0..100 {
        let count = db
            .with_read(|conn| {
                let mut stmt = conn.prepare(sql)?;
                let mut rows = stmt.query([])?;
                match rows.next()? {
                    Some(row) => Ok(row.get::<_, i64>(0)?),
                    None => Ok(0),
                }
            })
            .unwrap();
        if count > 0 {
            return count;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    0
}

/// The site's facts, in the site's own file.
fn facts(sql: &str) -> String {
    let alias = sumimi::service::db::site_alias("website-1");
    sql.replace("website_event", &format!("{alias}.website_event"))
}

/// The token the control plane needs.
fn token() -> String {
    sumimi::service::auth::issue_token("test-secret", "admin", "admin", "admin").unwrap()
}

/// The request the Umami SDK sends.
fn request(body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/send")
        .header("content-type", "application/json")
        .header("x-umami-website-id", "website-1")
        .header("x-umami-hostname", "example.com")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// A hit that carries everything a switch can turn off.
fn hit() -> String {
    serde_json::json!({
        "type": "event",
        "payload": {
            "url": "https://example.com/post?utm_source=news&gclid=abc123",
            "referrer": "https://news.example.com/item?id=7",
            "title": "The page",
            "name": "pageview",
            "hostname": "example.com",
            "language": "en-US",
            "screen": "1920x1080",
            "lcp": 1200.5,
            "inp": 80.0,
            "cls": 0.02,
            "fcp": 700.0,
            "ttfb": 90.0,
        }
    })
    .to_string()
}

/// The value of one column of the first row — **`None` when it is not set**.
fn column(db: &Db, name: &str) -> Option<String> {
    let sql = facts(&format!("SELECT {name} FROM website_event LIMIT 1"));
    db.with_read(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        match rows.next()? {
            Some(row) => Ok(row.get::<_, Option<String>>(0)?),
            None => Ok(None),
        }
    })
    .unwrap()
}

/// The value of one **number** column of the first row — **`None` when it is
/// not set**.
fn number(db: &Db, name: &str) -> Option<f64> {
    let sql = facts(&format!("SELECT {name} FROM website_event LIMIT 1"));
    db.with_read(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        match rows.next()? {
            Some(row) => Ok(row.get::<_, Option<f64>>(0)?),
            None => Ok(None),
        }
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_says_nothing_inherits_the_instance() {
    let (app, db, _guard) = app("inherit", "{}", |_| {});
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    // **The instance's default is the one Umami has** (the owner's call, and
    // measured on a real Umami v2.20.2 instance): the title, the query string,
    // the referrer's path and query, the language, the screen and the click
    // ids' values are kept — so that an instance which came from Umami keeps
    // collecting the same thing, and the numbers do not drift after the
    // migration.
    //
    // **The raw address and the raw agent are not kept** — Umami keeps
    // neither, and they are the visitor's. **The web vitals are not kept
    // either** — they are the largest thing stored per row (a third of the
    // table, measured), and only a site that looks at them needs them.
    assert_eq!(column(&db, "page_title").as_deref(), Some("The page"));
    assert_eq!(column(&db, "gclid").as_deref(), Some("abc123"));
    assert_eq!(
        column(&db, "url_query").as_deref(),
        Some("utm_source=news&gclid=abc123")
    );
    assert_eq!(column(&db, "referrer_path").as_deref(), Some("/item"));
    assert_eq!(column(&db, "referrer_query").as_deref(), Some("id=7"));
    assert_eq!(column(&db, "lcp"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_can_turn_the_click_ids_off() {
    let (app, db, _guard) = app("click-ids", r#"{"store_click_ids": false}"#, |config| {
        // The instance stores them — the site is the one that says no.
        config.store_click_ids = true;
    });
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(column(&db, "gclid"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_can_turn_the_click_ids_on() {
    let (app, db, _guard) = app("click-ids-on", r#"{"store_click_ids": true}"#, |config| {
        config.store_click_ids = false;
    });
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(column(&db, "gclid").as_deref(), Some("abc123"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_can_turn_the_web_vitals_on() {
    let (app, db, _guard) = app("vitals", r#"{"store_web_vitals": true}"#, |_| {});
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(number(&db, "lcp"), Some(1200.5));
    assert_eq!(number(&db, "inp"), Some(80.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_can_turn_the_title_off() {
    let (app, db, _guard) = app("titles", r#"{"store_titles": false}"#, |config| {
        config.store_titles = true;
    });
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(column(&db, "page_title"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_referrers_path_and_query_are_two_switches() {
    let (app, db, _guard) = app("referrer", r#"{"store_referrer_query": false}"#, |_| {});
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    // The path stays (Plausible keeps it too) — the query goes.
    assert_eq!(column(&db, "referrer_path").as_deref(), Some("/item"));
    assert_eq!(column(&db, "referrer_query"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_referrers_query_can_stay_while_the_path_goes() {
    let (app, db, _guard) = app("referrer-path", r#"{"store_referrer_path": false}"#, |config| {
        // The instance keeps the referrer's query — the site is the one that
        // turns the path off.
        config.store_referrer_query = true;
    });
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(column(&db, "referrer_path"), None);
    assert_eq!(column(&db, "referrer_query").as_deref(), Some("id=7"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_can_turn_the_language_and_the_screen_off() {
    let (app, db, _guard) = app(
        "language",
        r#"{"store_language": false, "store_screen": false}"#,
        |_| {},
    );
    let response = app.oneshot(request(&hit())).await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(written(&db, &facts("SELECT count(*) FROM website_event")).await, 1);

    assert_eq!(column(&db, "language"), None);
    assert_eq!(column(&db, "screen"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_settings_survive_a_round_trip() {
    let (app, db, _guard) = app("round-trip", r#"{"store_click_ids": false}"#, |_| {});

    // The site is asked what its settings are.
    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/websites/website-1")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response.status().is_success());
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["settings"]["store_click_ids"], serde_json::json!(false));

    // And the row behind it says the same.
    let stored: Option<String> = db
        .with_read(|conn| {
            let mut stmt = conn.prepare("SELECT settings FROM website WHERE id = 'website-1'")?;
            let mut rows = stmt.query([])?;
            match rows.next()? {
                Some(row) => Ok(row.get::<_, Option<String>>(0)?),
                None => Ok(None),
            }
        })
        .unwrap();
    let stored: serde_json::Value =
        serde_json::from_str(stored.as_deref().expect("the settings are stored")).unwrap();
    assert_eq!(
        stored,
        serde_json::json!({"store_click_ids": false}),
        "the settings are stored as they were given"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_that_is_not_ours_is_refused() {
    let (app, _db, _guard) = app("unknown", "{}", |_| {});

    let body = serde_json::json!({"settings": {"store_everything": true}}).to_string();
    let response = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/websites/website-1")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        !response.status().is_success(),
        "a name that is not a switch must be refused"
    );
}

/// **The instance's own default is what the collection path obeys** — and the
/// dashboard changes it without a restart.
///
/// The environment is where the default starts; what the dashboard sets is
/// what the rows are.
#[tokio::test]
async fn the_instance_default_is_what_the_collection_path_obeys() {
    let (app, db, _guard) = app("instance-default", r#"{}"#, |config| {
        config.store_titles = true;
    });

    // The dashboard turns the instance's default off.
    let answer = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/switches")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::from(r#"{"store_titles": false}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);

    // And the title is not kept, even though the deployment says it is.
    let _ = app.clone().oneshot(request(&hit())).await.unwrap();
    written(&db, &facts("SELECT COUNT(*) FROM website_event")).await;

    let titles = db
        .with_read(|conn| {
            let mut stmt = conn.prepare(&facts(
                "SELECT COUNT(*) FROM website_event WHERE page_title IS NOT NULL AND page_title <> ''",
            ))?;
            let mut rows = stmt.query([])?;
            match rows.next()? {
                Some(row) => Ok(row.get::<_, i64>(0)?),
                None => Ok(0),
            }
        })
        .unwrap();
    assert_eq!(
        titles, 0,
        "the instance's default says the title is not kept, so it is not kept"
    );
}

/// **A name we do not know is a mistake** — and it is caught at the door.
#[tokio::test]
async fn an_unknown_switch_is_refused() {
    let (app, _db, _guard) = app("unknown-switch", r#"{}"#, |_| {});

    let answer = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/switches")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::from(r#"{"nope": true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(answer.status(), 400);
}

/// **The defaults are Umami's** — so that an instance which came from Umami
/// collects the same thing, and the numbers do not drift after the migration.
///
/// Measured on a real Umami v2.20.2 instance (7.3 million events).
#[test]
fn the_defaults_are_umamis() {
    let config = Config::from_env_and_flags(
        sumimi::service::config::Paths::new(
            Some(std::env::temp_dir()),
            Some(std::env::temp_dir().join("sumimi.duckdb")),
            "duckdb",
        ),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();

    // Umami keeps these.
    assert!(config.store_titles, "Umami keeps the title");
    assert!(config.keep_query, "Umami keeps the query string");
    assert!(config.store_referrer_path, "Umami keeps the referrer's path");
    assert!(config.store_referrer_query, "Umami keeps the referrer's query");
    assert!(config.store_referrer_path, "Umami keeps the referrer's path");
    assert!(config.store_click_ids, "Umami keeps the click ids' values");
    assert!(config.store_language, "Umami keeps the language");
    assert!(config.store_screen, "Umami keeps the screen");

    // And Umami does not keep these.
    assert!(!config.store_raw, "Umami keeps neither the address nor the agent");
    assert!(!config.store_coordinates, "Umami has no coordinates");
    assert!(!config.store_web_vitals, "Umami v2 has no web vitals");
}
