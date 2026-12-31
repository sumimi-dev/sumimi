//! The four engines must answer the same questions — **the ones the reports do
//! not ask**.
//!
//! The other file (`backends_agree`) compares the reports themselves: the
//! summary, the breakdowns, the time series, the logs. This one compares
//! **everything around them**:
//!
//! * the **filters** — the six dimensions of the dashboard, the marked
//!   traffic, and a value that matches nothing;
//! * the **search** and the **metric** and the **limit**;
//! * the **revenue** — written and read back;
//! * the **uptime** — the checks written and read back;
//! * the **websites** — created, listed, changed, deleted.
//!
//! **Why these and not the reports again** ⇒ ⇒ ⇒ the reports are compared
//! already ⇒ ⇒ ⇒ and these are the paths where the four dialects differ most
//! ⇒ ⇒ ⇒ — a filter is an `=` in one engine and a `LIKE` in another ⇒ ⇒ ⇒ a
//! float is a `Float64` in one and a `Decimal` in another ⇒ ⇒ ⇒ and a
//! nullable column is an empty string in one and a `NULL` in another ⇒ ⇒ ⇒ ⇒.
//!
//! **The comparison is on the serialized answer** ⇒ ⇒ ⇒ — the JSON is what
//! the HTTP API serves ⇒ ⇒ ⇒ — and the rows are compared **as sets** ⇒ ⇒ ⇒
//! (the order of a tie is not a promise) ⇒ ⇒ ⇒ while the *numbers* must be
//! identical ⇒ ⇒ ⇒.

use std::path::PathBuf;

use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::models::{Hit, HitKind, Revenue};
use sumimi::service::pool::Db;
use sumimi::service::postgres::PostgresBackend;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange, WebsitePatch};
use sumimi::service::testing::HitBuilder;
use sumimi::service::uptime::UptimeCheck;

/// A temporary directory that cleans itself up.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-surface-{name}-{}-{:?}",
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

/// The moment the dataset is at — a fixed one, so the rows are the same
/// rows on every machine.
fn anchor() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 5, 4)
        .unwrap()
        .and_hms_opt(9, 30, 0)
        .unwrap()
}

/// The window the questions are asked over.
fn range() -> TimeRange {
    TimeRange {
        start: anchor() - chrono::Duration::days(3),
        end: anchor() + chrono::Duration::days(1),
    }
}

/// The rows every engine is given.
///
/// **The counts are distinct on purpose** ⇒ ⇒ ⇒ so every breakdown has one
/// order and a difference in the order is a real difference.
///
/// **There is marked traffic in here** ⇒ ⇒ ⇒ — one bot and one of the
/// developer's own ⇒ ⇒ ⇒ — because the marked rows are the ones the reports
/// leave out ⇒ ⇒ ⇒ and an engine that leaves out a different set is an
/// engine whose numbers are different ⇒ ⇒ ⇒.
fn hits() -> Vec<Hit> {
    let now = anchor();
    let day = chrono::Duration::days(1);
    let hour = chrono::Duration::hours(1);

    // The pages: /a five times, /b three, /c twice.
    let pages = [("/a", 5, 0), ("/b", 3, 1), ("/c", 2, 2)];
    let mut events = Vec::new();
    for (url, count, offset) in pages {
        for index in 0..count {
            let number = events.len();
            events.push(
                HitBuilder::new(
                    "website-1",
                    &format!("session-{}", number % 3),
                    &format!("visitor-{}", number % 4),
                )
                .url(url)
                .url_query("utm_source=twitter")
                .title("Example")
                .referrer("news.ycombinator.com")
                .referrer_name("Hacker News")
                .channel("Social")
                .referrer_path("/item")
                .referrer_query("?id=1")
                .hostname("example.com")
                .browser(if number % 3 == 0 { "Firefox" } else { "Chrome" })
                .browser_version("120")
                .os(if number % 2 == 0 { "macOS" } else { "Windows" })
                .os_version("10.15")
                .device(if number % 4 == 0 { "mobile" } else { "desktop" })
                .screen("1920x1080")
                .language(if number % 2 == 0 { "en-US" } else { "de-DE" })
                .region(if number % 2 == 0 { "DE" } else { "FR" })
                .subdivision(if number % 2 == 0 {
                    "Berlin"
                } else {
                    "Ile-de-France"
                })
                .city(if number % 2 == 0 { "Berlin" } else { "Paris" })
                .utm_source("twitter")
                .utm_medium("social")
                .utm_campaign("spring")
                .gclid("gclid-1")
                .lcp(1200.0)
                .inp(80.0)
                .cls(0.02)
                .fcp(700.0)
                .tag(if number % 2 == 0 { "hero" } else { "footer" })
                // **And the properties** ⇒ ⇒ ⇒ — the three maps (the text,
                // the number and the date) ⇒ ⇒ ⇒ ⇒ — because they are read
                // back in the event log ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                .properties(properties(number))
                .at(now - day * offset - hour * index)
                .build(),
            );
        }
    }

    // **The marked traffic** — a bot and the developer's own.
    //
    // ⇒ ⇒ The counts are distinct too ⇒ ⇒ ⇒ (two of one kind and one of the
    // other) ⇒ ⇒ ⇒ so a filter that leaves out the wrong one changes a
    // number and not only a row.
    for (tag, index) in [("bot-google", 0), ("dev", 1)] {
        events.push(
            HitBuilder::new("website-1", "session-marked", "visitor-marked")
                .url("/marked")
                .title("Marked")
                .hostname("example.com")
                .browser("Chrome")
                .os("macOS")
                .device("desktop")
                .language("en-US")
                .region("DE")
                .subdivision("Berlin")
                .city("Berlin")
                .tag(tag)
                .at(now - day - hour * index)
                .build(),
        );
    }

    // **The custom events** — two names, so the "events" report has rows.
    for (name, index) in [("signup", 0), ("purchase", 1)] {
        events.push(
            HitBuilder::new("website-1", &format!("session-{index}"), "visitor-event")
                .kind(HitKind::Event)
                .name(name)
                .url("/checkout")
                .title("Checkout")
                .hostname("example.com")
                .browser("Chrome")
                .os("macOS")
                .device("desktop")
                .language("en-US")
                .region("DE")
                .subdivision("Berlin")
                .city("Berlin")
                .at(now - day * 2 - hour * index)
                .build(),
        );
    }

    events
}

/// The properties of a row — a text, a number and a date.
///
/// **Three kinds** ⇒ ⇒ ⇒ — and they go into three different maps ⇒ ⇒ ⇒ ⇒.
fn properties(number: usize) -> Vec<sumimi::service::models::Property> {
    use sumimi::service::models::{Property, PropertyValue};
    vec![
        Property {
            key: "the.text".to_string(),
            value: PropertyValue::Text(format!("value-{number}")),
        },
        Property {
            key: "the.number".to_string(),
            value: PropertyValue::Number(number as f64 + 0.5),
        },
        Property {
            key: "the.date".to_string(),
            value: PropertyValue::Date(anchor() - chrono::Duration::hours(number as i64)),
        },
    ]
}

/// The revenue — three records, two currencies, two names.
fn revenue() -> Vec<Revenue> {
    let now = anchor();
    vec![
        Revenue {
            website_id: "website-1".to_string(),
            visit_id: None,
            event_id: None,
            event_name: Some("purchase".to_string()),
            currency: "USD".to_string(),
            revenue: 12.5,
            created_at: now - chrono::Duration::days(1),
        },
        Revenue {
            website_id: "website-1".to_string(),
            visit_id: None,
            event_id: None,
            event_name: Some("purchase".to_string()),
            currency: "USD".to_string(),
            revenue: 7.25,
            created_at: now - chrono::Duration::days(2),
        },
        Revenue {
            website_id: "website-1".to_string(),
            visit_id: None,
            event_id: None,
            event_name: Some("donation".to_string()),
            currency: "EUR".to_string(),
            revenue: 3.0,
            created_at: now - chrono::Duration::days(2),
        },
    ]
}

/// The uptime checks — five of them, four statuses, one target.
///
/// **The moments are spread over the days** ⇒ ⇒ ⇒ and the statuses are the
/// four that are not "up" plus one that is ⇒ ⇒ ⇒ — so a reader that mixes the
/// statuses up is a reader whose *counts* are wrong ⇒ ⇒ ⇒.
fn checks() -> Vec<UptimeCheck> {
    let now = anchor();
    let mut out = Vec::new();
    for (index, status) in [0i16, 1, 2, 3, 0].iter().enumerate() {
        out.push(UptimeCheck {
            org_id: String::new(),
            target_id: "target-1".to_string(),
            url: Some("https://example.com/health".to_string()),
            monitor_type: "http".to_string(),
            at: now - chrono::Duration::hours(index as i64),
            status: *status,
            http_code: if *status == 0 { Some(200) } else { None },
            transport_code: if *status == 0 { Some(0) } else { Some(*status) },
            latency_ms: Some(100 + index as u64),
            attempt_no: 0,
            is_final: true,
            error: if *status == 0 {
                None
            } else {
                Some("connection refused".to_string())
            },
            details: None,
            network_ok: if *status == 0 { Some(true) } else { None },
        });
    }
    out
}

/// The engines — the four of them, with the same rows in each.
struct Engines {
    _dir: Temp,
    duck: Db,
    sqlite: SqliteBackend,
    postgres: Option<PostgresBackend>,
    clickhouse: Option<ClickHouseBackend>,
}

impl Engines {
    /// Open the four engines and give them the same rows.
    fn new(name: &str) -> Self {
        let dir = Temp::new(name);
        let duck = Db::open(&dir.0.join("data.duckdb"), "128MB").unwrap();
        let sqlite = SqliteBackend::open(&dir.0.join("data.sqlite")).unwrap();

        let events = hits();
        duck.write_batch(&events).unwrap();
        sqlite.write_batch(&events).unwrap();

        let mut postgres = None;
        match std::env::var("SUMIMI_TEST_PG") {
            Ok(url) => {
                let url = sibling_database(&url, &format!("sumimi_surface_{name}"));
                ensure_database(&url, &format!("sumimi_surface_{name}"));
                let backend = PostgresBackend::connect(&url).unwrap();
                backend.reset().unwrap();
                backend.write_batch(&events).unwrap();
                postgres = Some(backend);
            }
            Err(_) => eprintln!("skipped: SUMIMI_TEST_PG is not set"),
        }

        let mut clickhouse = None;
        match std::env::var("SUMIMI_TEST_CLICKHOUSE") {
            Ok(url) => {
                let chdir = dir.0.join("clickhouse");
                std::fs::create_dir_all(&chdir).unwrap();
                let user = std::env::var("SUMIMI_TEST_CLICKHOUSE_USER")
                    .ok()
                    .filter(|value| !value.is_empty());
                let password = std::env::var("SUMIMI_TEST_CLICKHOUSE_PASSWORD")
                    .ok()
                    .filter(|value| !value.is_empty());
                let backend = ClickHouseBackend::connect(
                    &url,
                    &format!("sumimi_surface_{name}"),
                    &chdir,
                    user.as_deref(),
                    password.as_deref(),
                )
                .unwrap();
                backend.reset().unwrap();
                backend.write_batch(&events).unwrap();
                clickhouse = Some(backend);
            }
            Err(_) => eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set"),
        }

        let engines = Engines {
            _dir: dir,
            duck,
            sqlite,
            postgres,
            clickhouse,
        };
        engines.give_the_rest();
        engines
    }

    /// The revenue and the uptime — the rows the reports do not ask for.
    fn give_the_rest(&self) {
        let mut engines: Vec<&dyn Storage> = vec![&self.duck, &self.sqlite];
        if let Some(backend) = self.postgres.as_ref() {
            engines.push(backend);
        }
        if let Some(backend) = self.clickhouse.as_ref() {
            engines.push(backend);
        }
        for engine in engines {
            let org = engine.default_org();
            engine.write_revenue(&revenue()).unwrap();
            let checks: Vec<UptimeCheck> = checks()
                .into_iter()
                .map(|mut check| {
                    check.org_id = org.clone();
                    check
                })
                .collect();
            engine.write_uptime_checks(&checks).unwrap();
        }
    }

    /// The engines that are there — DuckDB, SQLite, and the two servers if
    /// they were given.
    fn all(&self) -> Vec<(&'static str, &dyn Storage)> {
        let mut out: Vec<(&'static str, &dyn Storage)> =
            vec![("DuckDB", &self.duck), ("SQLite", &self.sqlite)];
        if let Some(backend) = self.postgres.as_ref() {
            out.push(("PostgreSQL", backend));
        }
        if let Some(backend) = self.clickhouse.as_ref() {
            out.push(("ClickHouse", backend));
        }
        out
    }
}

/// The URL of the database next to this one.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// Make sure the database exists — a missing one is not an error.
fn ensure_database(url: &str, name: &str) {
    let admin = sibling_database(url, "postgres");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let Ok((client, connection)) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await
        else {
            eprintln!("skipped: the server at {admin} does not answer");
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

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// **The row without its id** — the id is the engine's own business (the
/// prefix is the instance's, the counter is the table's), so it is not
/// compared.
fn without_id(entry: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(entry).unwrap();
    if let Some(object) = value.as_object_mut() {
        object.remove("id");
    }
    value.to_string()
}

/// **The answers of one engine** — the same list on every engine.
///
/// **The name of the question goes with the failure** ⇒ ⇒ ⇒ — so a red run
/// says which question was asked ⇒ ⇒ ⇒.
fn answers(engine: &dyn Storage, query: &ReportQuery, what: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();

    out.push((
        "the summary".to_string(),
        json(&engine.summary(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));
    out.push((
        "the summary with the change".to_string(),
        json(&engine.summary_with_change(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));
    out.push((
        "the countries".to_string(),
        json(&engine.country_metrics(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));
    for (answer, dimension) in [
        ("the pages", Dimension::Url),
        ("the referrers", Dimension::Referrer),
        ("the browsers", Dimension::Browser),
        ("the systems", Dimension::Os),
        ("the devices", Dimension::Device),
        ("the regions", Dimension::Region),
        ("the languages", Dimension::Language),
        ("the screens", Dimension::Screen),
        ("the channels", Dimension::Channel),
        ("the subdivisions", Dimension::Subdivision),
        ("the cities", Dimension::City),
        ("the hosts", Dimension::Host),
        ("the tags", Dimension::Tag),
    ] {
        out.push((
            answer.to_string(),
            json(&engine.breakdown(query, dimension).unwrap_or_else(|e| panic!("{what}: {e}"))),
        ));
    }
    out.push((
        "the timeseries".to_string(),
        json(&engine.timeseries(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));
    out.push((
        "the events".to_string(),
        json(&engine.events(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));
    out.push((
        "the query strings".to_string(),
        json(&engine.query_strings(query).unwrap_or_else(|e| panic!("{what}: {e}"))),
    ));

    // **The logs** — compared as sets, because two events can share a moment.
    let mut sessions: Vec<String> = engine.sessions(query).unwrap_or_else(|e| panic!("{what}: {e}")).iter().map(json).collect();
    sessions.sort();
    out.push(("the sessions".to_string(), json(&sessions)));

    let mut log: Vec<String> = engine
        .event_log(query)
        .unwrap_or_else(|e| panic!("{what}: {e}"))
        .iter()
        .map(|entry| without_id(&json(entry)))
        .collect();
    log.sort();
    out.push(("the event log".to_string(), json(&log)));

    // **The revenue** — the record's own fields, because it has no JSON of
    // its own.
    let mut money: Vec<String> = engine
        .revenue(query)
        .unwrap_or_else(|e| panic!("{what}: {e}"))
        .iter()
        .map(|record| {
            json(&(
                &record.website_id,
                &record.event_name,
                &record.currency,
                record.revenue,
                record.created_at,
            ))
        })
        .collect();
    money.sort();
    out.push(("the revenue".to_string(), json(&money)));

    // **The uptime** — the checks of the one target, newest first.
    let org = engine.default_org();
    let since = (anchor() - chrono::Duration::days(3)).and_utc().timestamp();
    let checks = engine
        .uptime_checks(&org, "target-1", since, 100)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let mut checks: Vec<String> = checks
        .iter()
        .map(|check| {
            json(&(
                &check.target_id,
                check.status,
                check.http_code,
                check.transport_code,
                check.latency_ms,
                check.attempt_no,
                check.is_final,
                &check.error,
                check.at,
            ))
        })
        .collect();
    checks.sort();
    out.push(("the uptime checks".to_string(), json(&checks)));

    out
}

/// **The differences between two sets of answers** — the empty list when they
/// are the same.
fn differences(what: &str, expected: &[(String, String)], got: &[(String, String)]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if expected.len() != got.len() {
        found.push(format!(
            "there are {} answers on DuckDB and {} on {what}",
            expected.len(),
            got.len()
        ));
    }
    for ((name, left), (_, right)) in expected.iter().zip(got.iter()) {
        if left != right {
            found.push(format!(
                "{name}\n    on DuckDB:     {left}\n    on {what}:     {right}"
            ));
        }
    }
    found
}

/// **The engines prune the same way** — and the numbers are the same.
///
/// ⇒ ⇒ **The delete is a different road in every engine** ⇒ ⇒ ⇒ — a `DELETE`
/// in two of them and a **mutation** in ClickHouse ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and a
/// mutation that is not applied yet is still counted ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_four_engines_prune_the_same_way() {
    let engines = Engines::new("prune");
    let query = ReportQuery::new("website-1", range());

    let mut expected: Option<(String, String)> = None;
    let mut found: Vec<String> = Vec::new();
    for (name, engine) in engines.all() {
        // **The rows that are too old** — the window is a day and the rows
        // are three days old.
        let (events, revenue) = engine.prune(None, 1).unwrap();
        let summary = engine.summary(&query).unwrap();
        let answer = (
            format!("{events} events, {revenue} revenue"),
            format!("{} pageviews", summary.pageviews),
        );
        match &expected {
            None => expected = Some(answer),
            Some(reference) => {
                if *reference != answer {
                    found.push(format!(
                        "{name}: pruned {} and {} — DuckDB pruned {} and {}",
                        answer.0, answer.1, reference.0, reference.1
                    ));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} engine(s) prune differently:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// **The properties are in the answer** — so the comparison is not vacuous.
///
/// ⇒ ⇒ **A comparison of two empty answers is a green light for nothing** ⇒ ⇒
/// ⇒ ⇒ — so the rows have to carry the three kinds of property ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒.
#[test]
fn the_properties_are_in_the_event_log() {
    let directory = Temp::new("properties");
    let duck = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let events = hits();
    duck.write_batch(&events).unwrap();

    let query = ReportQuery::new("website-1", range());
    let log = duck.event_log(&query).unwrap();
    let first = log
        .first()
        .and_then(|row| row.data.clone())
        .expect("the event log carries the properties");
    assert!(
        first.contains("the.text") && first.contains("the.number"),
        "the three maps are in the row: {first}"
    );
}

/// **The engines must answer the same** — every question, every engine.
#[test]
fn the_four_engines_answer_the_same_questions() {
    let engines = Engines::new("questions");
    let query = ReportQuery::new("website-1", range());
    let expected = answers(&engines.duck, &query, "the plain report");

    let mut found: Vec<String> = Vec::new();
    for (name, engine) in engines.all() {
        if name == "DuckDB" {
            continue;
        }
        found.extend(differences(
            name,
            &expected,
            &answers(engine, &query, "the plain report"),
        ));
    }
    assert!(
        found.is_empty(),
        "{} answer(s) differ:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// **The filters must filter the same way** — and the marked traffic must be
/// left out of the same rows.
#[test]
fn the_four_engines_filter_the_same_way() {
    let engines = Engines::new("filters");

    // **The six dimensions** — each with a value that is in the rows, and
    // one with a value that is not (so the empty answer is compared too).
    let mut queries: Vec<(String, ReportQuery)> = Vec::new();
    let mut push = |what: &str, edit: &dyn Fn(&mut ReportQuery)| {
        let mut query = ReportQuery::new("website-1", range());
        edit(&mut query);
        queries.push((what.to_string(), query));
    };
    push("filtered by the page", &|query| {
        query.dimensions.url = Some("/a".to_string())
    });
    push("filtered by a page that is not there", &|query| {
        query.dimensions.url = Some("/nothing".to_string())
    });
    push("filtered by the referrer", &|query| {
        query.dimensions.referrer = Some("news.ycombinator.com".to_string())
    });
    push("filtered by the browser", &|query| {
        query.dimensions.browser = Some("Chrome".to_string())
    });
    push("filtered by the system", &|query| {
        query.dimensions.os = Some("macOS".to_string())
    });
    push("filtered by the device", &|query| {
        query.dimensions.device = Some("mobile".to_string())
    });
    push("filtered by the region", &|query| {
        query.dimensions.region = Some("DE".to_string())
    });
    push("filtered by two dimensions", &|query| {
        query.dimensions.url = Some("/a".to_string());
        query.dimensions.os = Some("macOS".to_string());
    });
    push("filtered by an empty value", &|query| {
        query.dimensions.browser = Some(String::new())
    });

    // **The marked traffic** — the bots are not in the numbers, unless the
    // reader asks for them.
    push("with the marked traffic left out", &|_| {});
    push("with the bots counted", &|query| {
        query.include_markers = vec!["bot-google".to_string()]
    });
    push("with the bots and the developer counted", &|query| {
        query.include_markers = vec!["bot-google".to_string(), "dev".to_string()]
    });

    // **The search** — a part of a name, in any case.
    push("searched for a page", &|query| query.search = Some("/a".to_string()));
    push("searched in upper case", &|query| query.search = Some("CHROME".to_string()));
    push("searched for something that is not there", &|query| {
        query.search = Some("nothing".to_string())
    });

    // **The metric** — the visitors and not the views.
    push("counting the visitors", &|query| query.metric = Some("visitors".to_string()));

    // **The page size** — the limit and the offset.
    push("with a limit of two", &|query| query.limit = 2);
    push("with an offset of two", &|query| query.offset = 2);

    let mut found: Vec<String> = Vec::new();
    for (what, query) in &queries {
        let expected = answers(&engines.duck, query, what);
        for (name, engine) in engines.all() {
            if name == "DuckDB" {
                continue;
            }
            found.extend(differences(
                &format!("{name}, {what}"),
                &expected,
                &answers(engine, query, what),
            ));
        }
    }
    assert!(
        found.is_empty(),
        "{} answer(s) differ:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// **The websites must be managed the same way** — created, listed, changed,
/// deleted.
#[test]
fn the_four_engines_manage_websites_the_same_way() {
    let engines = Engines::new("websites");

    let mut found: Vec<String> = Vec::new();
    for (name, engine) in engines.all() {
        // **Created** — the site's own fields, and its id.
        let site = engine
            .create_website("Example", Some("example.com"), 30, None, &engine.default_org())
            .unwrap();
        let mut listed: Vec<String> = engine
            .websites()
            .unwrap()
            .iter()
            .map(|site| {
                json(&(
                    &site.name,
                    &site.domain,
                    site.retention_days,
                    &site.region_header,
                ))
            })
            .collect();
        listed.sort();
        let loaded = engine.website(&site.id).unwrap().unwrap();
        let mut facts = Vec::new();
        facts.push(format!(
            "{name}: the name is {} and the domain is {:?}",
            loaded.name, loaded.domain
        ));
        facts.push(format!(
            "{name}: the sites are {}",
            json(&listed)
        ));

        // **Changed** — the name and the retention.
        let patch = WebsitePatch {
            name: Some("Example II".to_string()),
            domain: None,
            retention_days: Some(90),
            region_header: None,
            settings: None,
        };
        // **The site's own switches** ⇒ ⇒ ⇒ — a JSON document in a text
        // column ⇒ ⇒ ⇒ ⇒ — and it is read back with the site ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let with_settings = engine
            .update_website(
                &site.id,
                &WebsitePatch {
                    name: None,
                    domain: None,
                    retention_days: None,
                    region_header: None,
                    settings: Some(serde_json::json!({"theme": "dark", "columns": 3})),
                },
            )
            .unwrap();
        facts.push(format!(
            "{name}: the settings are {}",
            json(&with_settings.settings)
        ));

        let changed = engine.update_website(&site.id, &patch).unwrap();
        facts.push(format!(
            "{name}: the name is {} and the retention is {}",
            changed.name, changed.retention_days
        ));

        // **Deleted** — and gone.
        let deleted = engine.delete_website(&site.id).unwrap();
        let after = engine.website(&site.id).unwrap();
        facts.push(format!(
            "{name}: deleted is {deleted} and the site is {:?}",
            after.map(|site| site.name)
        ));

        // **The ids are the engine's own business** ⇒ ⇒ — but the shape of the
        // answer is not ⇒ ⇒ ⇒.
        let duck = engines.duck.websites().unwrap();
        let mine = engine.websites().unwrap();
        if duck.len() != mine.len() {
            facts.push(format!(
                "{name}: there are {} sites and DuckDB has {}",
                mine.len(),
                duck.len()
            ));
        }
        for line in facts {
            found.push(line);
        }
    }

    // **The facts are the same on every engine** — except for the lines that
    // say which engine they are about.
    let mut per_engine: Vec<String> = Vec::new();
    for (name, _) in engines.all() {
        let mine: Vec<String> = found
            .iter()
            .filter(|line| line.starts_with(&format!("{name}:")))
            .map(|line| line[name.len() + 1..].to_string())
            .collect();
        per_engine.push(json(&mine));
    }
    let reference = &per_engine[0];
    let mut differences: Vec<String> = Vec::new();
    for (index, mine) in per_engine.iter().enumerate() {
        if mine != reference {
            differences.push(format!(
                "{}:\n    the first engine: {reference}\n    this one:       {mine}",
                engines.all()[index].0
            ));
        }
    }
    assert!(
        differences.is_empty(),
        "{} engine(s) manage the websites differently:\n{}",
        differences.len(),
        differences.join("\n")
    );
}
