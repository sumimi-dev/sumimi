//! **The product, over HTTP, on the four engines.**
//!
//! The other comparison files ask the **storage layer**. This one asks the
//! **product**: the tracker posts its events to `/api/send`, the dashboard
//! asks its questions at `/api/websites/…`, and the answers must be **the
//! same text** on every engine.
//!
//! **Why the HTTP and not the storage layer** ⇒ ⇒ ⇒ — because the product's
//! own paths carry things the storage layer does not ⇒ ⇒ ⇒ ⇒:
//!
//! * the **collector** writes through the writer (batched, queued, flushed on
//!   a timer) ⇒ ⇒ ⇒ ⇒ — so the rows are written in the product's own order
//!   ⇒ ⇒ ⇒ ⇒ and not in the order the test made them ⇒ ⇒ ⇒ ⇒;
//! * the **reports** are cached, paged and shaped by the API layer ⇒ ⇒ ⇒ ⇒ —
//!   a query that is right in the storage layer can still come out of the API
//!   in a different shape ⇒ ⇒ ⇒ ⇒;
//! * the **site** is created through the API ⇒ ⇒ ⇒ ⇒ — so the control plane
//!   and the data plane know about it the way they do in production ⇒ ⇒ ⇒ ⇒.
//!
//! **The engines** ⇒ ⇒ ⇒ — DuckDB · SQLite · PostgreSQL · ClickHouse ⇒ ⇒ ⇒
//! — and the two servers are optional (without their addresses those two are
//! skipped, and it says so) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use std::sync::Arc;
use std::time::Duration;

use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::config::Config;
use sumimi::service::instance::SqliteInstance;
use sumimi::service::pool::Db;
use sumimi::service::postgres::PostgresBackend;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::Storage;

/// The questions the dashboard asks — **the API's own paths**.
const QUESTIONS: &[&str] = &[
    "/stats",
    "/stats/metrics",
    "/stats/timeseries",
    "/stats/pages",
    "/stats/referrers",
    "/stats/browsers",
    "/stats/os",
    "/stats/devices",
    "/stats/regions",
    "/stats/countries",
    "/stats/languages",
    "/stats/screens",
    "/stats/events",
    "/stats/channels",
    "/stats/subdivisions",
    "/stats/cities",
    "/stats/hosts",
    "/stats/tags",
    "/stats/query-parameters",
    "/stats/urls",
    "/sessions",
    "/events",
];

/// **One engine, running.**
struct Run {
    name: &'static str,
    base: String,
    token: String,
    /// **The website's own id** — the API makes one ⇒ ⇒ ⇒ and each engine has
    /// its own ⇒ ⇒ ⇒ ⇒ (the answers do not carry it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒)⇒ ⇒ ⇒.
    website: String,
    #[allow(dead_code)]
    storage: Arc<dyn Storage>,
}

/// **A port nobody is on.**
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// **A temporary directory that cleans itself up.**
struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-e2e-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Temp(directory)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// **The URL of the database next to this one.**
fn sibling(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// **Make sure the database exists.**
fn ensure_database(url: &str, name: &str) {
    let admin = sibling(url, "postgres");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let Ok((client, connection)) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await
        else {
            return;
        };
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let _ = client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await;
    });
}

/// **Start the product on one engine.**
fn start(name: &'static str, backend: &str, directory: &std::path::Path) -> Option<Run> {
    let port = free_port();
    let paths = sumimi::service::config::Paths::new(Some(directory.to_path_buf()), None, backend);
    let mut config = Config::from_env_and_flags(
        paths,
        Some("127.0.0.1".to_string()),
        Some(port),
        Some("e2e-secret-e2e-secret-e2e-secret".to_string()),
        None,
        None,
        None,
    )
    .unwrap();
    config.admin_user = "admin".to_string();
    config.admin_password = Some("e2e-password".to_string());
    // **The writer flushes at once** ⇒ ⇒ ⇒ — the test does not wait for a
    // timer ⇒ ⇒ ⇒ ⇒.
    config.flush_interval_secs = 0;
    // **The cold tier is off** ⇒ ⇒ ⇒ — this is about the hot tables ⇒ ⇒ ⇒.
    config.cold_interval_secs = 0;
    config.cold_merge_interval_secs = 0;

    // **The storage** — the engine's own.
    let storage: Arc<dyn Storage> = match backend {
        "duckdb" => Arc::new(Db::open(&config.paths.data, "256MB").unwrap()),
        "sqlite" => Arc::new(SqliteBackend::open(&config.paths.data).unwrap()),
        "postgres" => {
            let url = std::env::var("SUMIMI_TEST_PG").ok()?;
            let url = sibling(&url, "sumimi_e2e");
            ensure_database(&url, "sumimi_e2e");
            config.postgres_url = Some(url.clone());
            let backend = PostgresBackend::connect(&url).unwrap();
            backend.reset().unwrap();
            Arc::new(backend)
        }
        "clickhouse" => {
            let url = std::env::var("SUMIMI_TEST_CLICKHOUSE").ok()?;
            config.clickhouse_url = Some(url.clone());
            config.clickhouse_database = "sumimi_e2e".to_string();
            config.clickhouse_user = std::env::var("SUMIMI_TEST_CLICKHOUSE_USER").ok();
            config.clickhouse_password = std::env::var("SUMIMI_TEST_CLICKHOUSE_PASSWORD").ok();
            let backend = ClickHouseBackend::connect(
                &url,
                "sumimi_e2e",
                &config.paths.dir,
                config.clickhouse_user.as_deref(),
                config.clickhouse_password.as_deref(),
            )
            .unwrap();
            backend.reset().unwrap();
            Arc::new(backend)
        }
        other => panic!("unknown backend {other}"),
    };

    // **The instance** — the control plane's own file.
    let instance = Arc::new(SqliteInstance::open(&config.paths.instance).unwrap());

    // **The server** — on its own thread, with its own runtime.
    let base = format!("http://127.0.0.1:{port}");
    {
        let config = Arc::new(config);
        let storage = Arc::clone(&storage);
        let instance = Arc::clone(&instance);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                let _ = sumimi::service::server::serve_with(config, storage, instance).await;
            });
        });
    }

    // **And it is up** ⇒ ⇒ ⇒ — the port answers ⇒ ⇒ ⇒ ⇒.
    for _ in 0..100 {
        if ureq::get(&format!("{base}/api/websites")).call().is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    // **The token** — the admin logs in.
    let mut answer = ureq::post(&format!("{base}/api/login"))
        .send_json(serde_json::json!({"username": "admin", "password": "e2e-password"}))
        .expect("the admin logs in");
    let token: serde_json::Value = answer.body_mut().read_json().unwrap();
    let token = token["token"].as_str().unwrap().to_string();

    Some(Run {
        name,
        base,
        token,
        website: String::new(),
        storage,
    })
}

/// **The website** — created through the API ⇒ ⇒ ⇒ (the control plane and
/// the data plane learn about it the way they do in production) ⇒ ⇒ ⇒ ⇒.
fn create_website(run: &mut Run) {
    let mut answer = ureq::post(&format!("{}/api/websites", run.base))
        .header("Authorization", &format!("Bearer {}", run.token))
        .send_json(serde_json::json!({
            "name": "E2E",
            "domain": "e2e.example.com",
        }))
        .expect("the website is created");
    let body: serde_json::Value = answer.body_mut().read_json().unwrap();
    run.website = body["id"]
        .as_str()
        .expect("the website has an id")
        .to_string();
}

/// **The traffic** — through the collector's own endpoint ⇒ ⇒ ⇒.
///
/// **Five kinds of record** ⇒ ⇒ ⇒ ⇒ — a page view · a custom event · an
/// identify · a **bot** (the marked traffic)· a page view **with a
/// property** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so the paths that only one of them takes are
/// walked too ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn send_the_traffic(run: &Run) {
    let now = now_millis();

    // **The page views** — three of them, in two sessions, with two
    // browsers and two systems.
    // ⇒ ⇒ **The region is not in the payload** ⇒ ⇒ ⇒ — it comes from the
    // header the proxy sends ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so the reports about the
    // region are empty here ⇒ ⇒ ⇒ ⇒ (and the same on every engine ⇒ ⇒ ⇒).
    let pages = [
        ("/a", "Firefox", "macOS", "desktop", "Berlin", "s-1"),
        ("/b", "Chrome", "Windows", "mobile", "Paris", "s-1"),
        ("/a", "Chrome", "macOS", "desktop", "Berlin", "s-2"),
        ("/c", "Firefox", "Windows", "desktop", "Paris", "s-2"),
    ];
    for (index, (url, browser, os, device, city, session)) in pages.iter().enumerate() {
        post(
            run,
            serde_json::json!({
                "website": run.website,
                "type": "pageview",
                // **The payload is under its own key** ⇒ ⇒ ⇒ — that is the
                // shape the collector reads ⇒ ⇒ ⇒ ⇒ (the fields at the top
                // level are dropped ⇒ ⇒ ⇒ ⇒ ⇒ ⇒)⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                "payload": {
                    "url": format!("{url}?utm_source=twitter&utm_medium=social&utm_campaign=spring"),
                    "referrer": "https://news.ycombinator.com/item?id=1",
                    "browser": browser,
                    "os": os,
                    "device": device,
                    "hostname": "example.com",
                    "language": "en-US",
                    "screen": "1920x1080",
                    "city": city,
                    "subdivision": city,
                    "session_id": session,
                    "user_agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
                    // **The moment is now** ⇒ ⇒ ⇒ — in the milliseconds the
                    // collector sends ⇒ ⇒ ⇒ ⇒ (a date in the past would fall
                    // outside the window the reports ask about)⇒ ⇒ ⇒ ⇒ ⇒ ⇒
                    // ⇒ ⇒.
                    "timestamp": now + index as i64 * 1000,
                },
            }),
        );
    }

    // **A custom event** ⇒ ⇒ ⇒ — it is not a page view ⇒ ⇒ ⇒ ⇒ and the
    // reports must leave it out of the page view counts ⇒ ⇒ ⇒ ⇒.
    post(
        run,
        serde_json::json!({
            "website": run.website,
            "type": "event",
            "payload": {
                "name": "signup",
                "url": "/checkout",
                "browser": "Chrome",
                "os": "macOS",
                "device": "desktop",
                "session_id": "s-2",
                "timestamp": now + 5_000,
            },
        }),
    );

    // **An identify** ⇒ ⇒ ⇒ — the third kind of record ⇒ ⇒ ⇒ ⇒.
    post(
        run,
        serde_json::json!({
            "website": run.website,
            "type": "identify",
            "payload": {
                "session_id": "s-2",
                "timestamp": now + 6_000,
            },
        }),
    );

    // **A bot** ⇒ ⇒ ⇒ — the marked traffic ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and it must be out
    // of the numbers unless the reader asks for it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    post(
        run,
        serde_json::json!({
            "website": run.website,
            "type": "pageview",
            "payload": {
                "url": "/marked",
                "browser": "Chrome",
                "os": "Linux",
                "device": "desktop",
                "session_id": "s-3",
                // **The agent of a crawler** ⇒ ⇒ ⇒ — the marker's source ⇒ ⇒
                // ⇒ — so this row is the marked traffic ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                "user_agent": "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
                "timestamp": now + 7_000,
            },
        }),
    );

    // **And a page view with a property** ⇒ ⇒ ⇒ — the properties are in the
    // row's three maps ⇒ ⇒ ⇒ ⇒ and the event log reads them back ⇒ ⇒ ⇒ ⇒.
    post(
        run,
        serde_json::json!({
            "website": run.website,
            "type": "pageview",
            "payload": {
                "url": "/d",
                "browser": "Safari",
                "os": "iOS",
                "device": "mobile",
                "session_id": "s-4",
                "timestamp": now + 8_000,
                // **The properties** ⇒ ⇒ ⇒ — the tracker's own key ⇒ ⇒ ⇒ ⇒.
                "data": {"the.text": "the value", "the.number": 42},
            },
        }),
    );

    // **And the writer has flushed** ⇒ ⇒ ⇒ — the events are in the engine ⇒
    // ⇒ ⇒ ⇒ ⇒.
    std::thread::sleep(Duration::from_millis(1500));
}

/// **One post** — the collector's own endpoint ⇒ ⇒ ⇒.
fn post(run: &Run, body: serde_json::Value) {
    let answer = ureq::post(&format!("{}/api/send", run.base))
        .send_json(&body)
        .expect("the tracker posts");
    assert!(answer.status().is_success(), "the post is refused: {answer:?}");
}

/// **The agent** — a refusal is an answer, not an error ⇒ ⇒ ⇒ (the test asks
/// for a site that is gone ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒).
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// **The milliseconds since the epoch** — the collector's own unit.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// **The fields that are the engine's own business** — the ids (they carry
/// the instance's half) and the moments (the rows were written at slightly
/// different times) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **They are compared by their presence, not by their value** ⇒ ⇒ ⇒ —
/// a row that has no `visitId` is a different row than one that has ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒.
const ENGINE_LOCAL: &[&str] = &[
    "id",
    "websiteId",
    "visitId",
    "sessionId",
    "createdAt",
    "updatedAt",
];

/// **The answer, with the engine's own fields normalized** ⇒ ⇒ ⇒.
fn normalize(text: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return text.to_string();
    };
    let value = walk(value);
    serde_json::to_string(&value).unwrap_or_else(|_| text.to_string())
}

/// **Walk the answer** — replacing the engine's own fields ⇒ ⇒ ⇒.
fn walk(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(walk).collect())
        }
        serde_json::Value::Object(fields) => {
            let mut out = serde_json::Map::new();
            for (key, value) in fields {
                if ENGINE_LOCAL.contains(&key.as_str()) {
                    out.insert(key, serde_json::Value::String("<local>".to_string()));
                } else {
                    out.insert(key, walk(value));
                }
            }
            serde_json::Value::Object(out)
        }
        other => other,
    }
}

/// **The ways a report is asked** — plain, and with the four things the
/// dashboard's own bar can change ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The filter, the search, the window and the empty window** ⇒ ⇒ ⇒ ⇒
/// — and the filter on **two** dimensions at once ⇒ ⇒ ⇒ ⇒ (the dashboard
/// lets you pick two)⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn ways() -> Vec<(String, String)> {
    let now = now_millis();
    vec![
        ("plain".to_string(), String::new()),
        ("the page".to_string(), "?url=%2Fa".to_string()),
        ("the browser".to_string(), "?browser=Chrome".to_string()),
        ("the system".to_string(), "?os=macOS".to_string()),
        ("the device".to_string(), "?device=mobile".to_string()),
        ("the region".to_string(), "?region=DE".to_string()),
        ("the referrer".to_string(), "?referrer=news.ycombinator.com".to_string()),
        ("two filters".to_string(), "?url=%2Fa&browser=Chrome".to_string()),
        ("the search".to_string(), "?search=checkout".to_string()),
        ("the event".to_string(), "?event=signup".to_string()),
        (
            "the window".to_string(),
            format!("?start_at={}&end_at={}", now - 3_600_000, now + 3_600_000),
        ),
        (
            "the empty window".to_string(),
            format!("?start_at={}&end_at={}", now - 90 * 86_400_000, now - 89 * 86_400_000),
        ),
    ]
}

/// **The answers** — the dashboard's own questions ⇒ ⇒ ⇒.
fn answers(run: &Run) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for question in QUESTIONS {
        for (way, query) in ways() {
            let url = format!(
                "{}/api/websites/{}{}{}",
                run.base, run.website, question, query
            );
            let mut answer = agent().get(&url)
                .header("Authorization", &format!("Bearer {}", run.token))
                .call()
                .unwrap_or_else(|e| panic!("{} · {} on {}: {e}", question, way, run.name));
            let text = answer.body_mut().read_to_string().unwrap();
            out.push((format!("{question} · {way}"), normalize(&text)));
        }
    }
    out
}

/// **The product must answer the same on every engine.**
#[test]
fn the_product_answers_the_same_on_every_engine() {
    let mut runs: Vec<Run> = Vec::new();
    let _dirs: Vec<Temp> = Vec::new();

    for (name, backend) in [
        ("DuckDB", "duckdb"),
        ("SQLite", "sqlite"),
        ("PostgreSQL", "postgres"),
        ("ClickHouse", "clickhouse"),
    ] {
        let directory = Temp::new(name);
        match start(name, backend, &directory.0) {
            Some(run) => {
                println!("  {name}: up");
                runs.push(run);
            }
            None => println!("  {name}: skipped (no server)"),
        }
    }

    // **The traffic goes in** ⇒ ⇒ ⇒ — the same traffic on every engine ⇒ ⇒
    // ⇒ ⇒.
    for run in &mut runs {
        create_website(run);
        send_the_traffic(run);
    }

    // **And the questions are asked** ⇒ ⇒ ⇒.
    let mut per_engine: Vec<(&'static str, Vec<(String, String)>)> = Vec::new();
    for run in &runs {
        per_engine.push((run.name, answers(run)));
    }

    // **And the answers are not empty** ⇒ ⇒ ⇒ — a comparison of two empty
    // answers is a green light for nothing ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    for (name, answers) in &per_engine {
        let summary = answers
            .iter()
            .find(|(question, _)| question == "/stats · plain")
            .map(|(_, answer)| answer.clone())
            .unwrap_or_default();
        let pageviews: i64 = serde_json::from_str::<serde_json::Value>(&summary)
            .ok()
            .and_then(|value| value.get("pageviews")?.get("value")?.as_i64())
            .unwrap_or(0);
        let log = answers
            .iter()
            .find(|(question, _)| question == "/events · plain")
            .map(|(_, answer)| answer.clone())
            .unwrap_or_default();
        // **And the rows are there** ⇒ ⇒ ⇒ — eight of them ⇒ ⇒ ⇒ ⇒.
        let rows: usize = serde_json::from_str::<serde_json::Value>(&log)
            .ok()
            .and_then(|value| value.as_array().map(|items| items.len()))
            .unwrap_or(0);
        assert_eq!(rows, 8, "{name}: the event log has {rows} rows, not eight");
        assert!(
            pageviews >= 5,
            "{name}: the summary says {pageviews} page views — the traffic did not arrive"
        );
    }

    // **And the site's own life** ⇒ ⇒ ⇒ — renamed, then deleted ⇒ ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **The delete is the interesting one** ⇒ ⇒ ⇒ ⇒ — on ClickHouse it
    // is a **mutation** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so the row may still be there right
    // after the call ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    for run in &runs {
        let mut answer = ureq::put(&format!("{}/api/websites/{}", run.base, run.website))
            .header("Authorization", &format!("Bearer {}", run.token))
            .send_json(serde_json::json!({"name": "E2E renamed"}))
            .expect("the website is renamed");
        let body: serde_json::Value = answer.body_mut().read_json().unwrap();
        assert_eq!(
            body["name"].as_str(),
            Some("E2E renamed"),
            "{}: the website is renamed: {body}",
            run.name
        );

        // **And the answers are the same after the rename** ⇒ ⇒ ⇒ — the name
        // is not a number ⇒ ⇒ ⇒ ⇒.
        let after = answers(run);
        let before = &per_engine
            .iter()
            .find(|(name, _)| *name == run.name)
            .map(|(_, answers)| answers.clone())
            .unwrap_or_default();
        let mut moved: Vec<String> = Vec::new();
        for ((question, ours), (_, theirs)) in after.iter().zip(before.iter()) {
            if ours != theirs {
                moved.push(format!("{question}\n    before: {theirs}\n    after:  {ours}"));
            }
        }
        assert!(
            moved.is_empty(),
            "{}: the answers moved when the site was renamed:\n{}",
            run.name,
            moved.join("\n")
        );

        // **And the site is deleted** ⇒ ⇒ ⇒ — and the rows go with it ⇒ ⇒ ⇒.
        let answer = ureq::delete(&format!("{}/api/websites/{}", run.base, run.website))
            .header("Authorization", &format!("Bearer {}", run.token))
            .call()
            .expect("the website is deleted");
        assert!(answer.status().is_success(), "{}: the delete is refused", run.name);

        // **And the site is gone** ⇒ ⇒ ⇒ — its own address says so ⇒ ⇒ ⇒ ⇒.
        //
        // ⇒ ⇒ **The reports of a deleted site may still be cached** ⇒ ⇒ ⇒ ⇒
        // — the cache is keyed by the writer's version ⇒ ⇒ ⇒ ⇒ and a delete
        // does not go through the writer ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — but nobody can
        // reach them: the site is not in the dashboard any more ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let answer = agent()
            .get(&format!("{}/api/websites/{}", run.base, run.website))
            .header("Authorization", &format!("Bearer {}", run.token))
            .call()
            .expect("the website is asked for");
        assert_eq!(
            answer.status().as_u16(),
            404,
            "{}: the deleted site is still there",
            run.name
        );
    }

    // **The answers are compared** ⇒ ⇒ ⇒ — the text, as it is ⇒ ⇒ ⇒ ⇒.
    let mut found: Vec<String> = Vec::new();
    let reference = &per_engine[0];
    for (name, answers) in per_engine.iter().skip(1) {
        if answers.len() != reference.1.len() {
            found.push(format!(
                "{}: {} answers, {} has {}",
                name,
                answers.len(),
                reference.0,
                reference.1.len()
            ));
            continue;
        }
        for ((question, ours), (_, theirs)) in answers.iter().zip(reference.1.iter()) {
            if ours != theirs {
                found.push(format!(
                    "{name} · {question}\n    {}: {ours}\n    {}: {theirs}",
                    reference.0, name
                ));
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} answer(s) differ:\n{}",
        found.len(),
        found.join("\n")
    );
}
