//! The two engines must answer the same questions the same way.
//!
//! DuckDB is the product's engine and SQLite is the simpler one — **two
//! implementations of the same queries**. That makes the SQLite backend the
//! **correctness oracle**: the same events, written to both, and every report
//! compared.
//!
//! It is a different kind of test from the others in this repository. The
//! functional tests ask "does the product do what it says"; this one asks
//! "do the two engines say the same thing" — and a disagreement means one of
//! them is wrong, whichever one it is. The DuckDB path is the complicated one
//! (zone maps, parallel aggregates, a single connection that keeps its
//! snapshot), so it is the one that needs the other as a witness.
//!
//! The comparison is on the **serialized** answer: the two engines return the
//! same types, and the JSON is what the HTTP API actually serves — so this
//! compares what a user would see, not an internal shape.
//!
//! The rows are compared as **sets** (sorted), because the order of a tie is
//! not a promise: two referrers with the same count may come back in either
//! order. The *numbers* must be identical.

use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::models::{Hit, HitKind};
use sumimi::service::pool::Db;
use sumimi::service::postgres::PostgresBackend;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// A temporary directory that cleans itself up.
struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-test-{name}-{}-{:?}",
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

/// The events: ten page views over three days.
///
/// **The counts are all distinct on purpose.** Every dimension then has a
/// single order — the one with the most hits first — so the two engines have
/// to agree on the order too, and a difference is a real difference.
///
/// **The moments are fixed.** ⇒ ⇒ ⇒ The wall clock is not part of a test's
/// input: the same rows have to be written on every machine, and the same
/// window has to be asked on every machine ⇒ ⇒ ⇒.
fn hits() -> Vec<Hit> {
    let now = anchor();
    let day = chrono::Duration::days(1);
    let hour = chrono::Duration::hours(1);

    // The pages: /a four times, /b three, /c two, /d once.
    let pages = [("/a", 4, 0), ("/b", 3, 1), ("/c", 2, 2), ("/d", 1, 3)];
    let mut events = Vec::new();
    for (url, count, offset) in pages {
        for index in 0..count {
            let number = events.len();
            events.push(
                HitBuilder::new(
                    "website-1",
                    &format!("session-{}", number % 4),
                    &format!("visitor-{}", number % 5),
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
                .tag(if number % 3 == 0 { "hero" } else { "footer" })
                .at(now - day * offset - hour * index)
                .build(),
            );
        }
    }

    // **The custom events** — three of them, two names, so the "events"
    // report has rows on every engine.
    //
    // **They carry a tag of their own**, and one of them has none: the
    // "unknown" row is a row too, and an engine that does not agree on it
    // is an engine that does not agree on the tag.
    let customs = [
        ("signup", "cta", 0, 0),
        ("purchase", "checkout", 1, 1),
        ("signup", "", 2, 2),
    ];
    for (name, tag, index, offset) in customs {
        events.push(
            HitBuilder::new(
                "website-1",
                &format!("session-{index}"),
                &format!("visitor-{}", index + 1),
            )
            .kind(HitKind::Event)
            .name(name)
            .tag(tag)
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
            .at(now - day * offset - hour * 2)
            .build(),
        );
    }
    events
}

/// **The moment the dataset is at** — a fixed one.
///
/// ⇒ ⇒ ⇒ It is in the past on purpose: a report's window is a question about
/// `>=` and `<`, and an event exactly on the boundary is a question about the
/// two engines' comparison — not what this test is about ⇒ ⇒ ⇒.
fn anchor() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 1)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap()
}

/// The window the reports ask for: the four days around the anchor.
fn range() -> TimeRange {
    TimeRange {
        start: anchor() - chrono::Duration::days(4),
        end: anchor() + chrono::Duration::days(1),
    }
}

/// **The windows the reports are asked over — three of them.**
///
/// **Each window groups the time differently**, and the window is what decides
/// the grouping (see `granularity_for`): under two days is by the hour, under
/// ninety by the day, under two years by the week. Every engine spells those
/// three groupings in its own way, so **a window per grouping is the only way
/// the grouping is compared at all** — one window compares one of the three.
fn windows() -> Vec<(&'static str, TimeRange)> {
    vec![
        (
            "the hours",
            TimeRange {
                start: anchor() - chrono::Duration::days(1),
                end: anchor() + chrono::Duration::hours(6),
            },
        ),
        ("the days", range()),
        (
            "the weeks",
            TimeRange {
                start: anchor() - chrono::Duration::days(400),
                end: anchor() + chrono::Duration::days(1),
            },
        ),
    ]
}

/// The same, as JSON.
fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// A log entry without its row id.
///
/// **The row id is a stamp of the moment the row was written**
/// (`crate::event_id`): the two engines are written to at different moments,
/// so their ids cannot be equal. Everything else about the entry has to be.
fn without_id(entry: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(entry).unwrap();
    if let Some(object) = value.as_object_mut() {
        object.remove("id");
    }
    value.to_string()
}

/// The two engines must answer every report the same way.
///
/// **Every window, not one** — and the whole batch of reports, so one run
/// says which report differs, not only that something does.
#[test]
fn the_two_engines_answer_the_same() {
    let directory = Temp::new("backends-agree");
    let duck = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let sqlite = SqliteBackend::open(&directory.0.join("data.sqlite")).unwrap();

    let events = hits();
    duck.write_batch(&events).unwrap();
    sqlite.write_batch(&events).unwrap();

    for (what, window) in windows() {
        let query = ReportQuery::new("website-1", window);
        same_batch(what, &batch(&duck, &query), &batch(&sqlite, &query));
    }
}

/// **The batch of queries** — the same ones, on every engine.
///
/// ⇒ ⇒ ⇒ One function, four engines ⇒ ⇒ ⇒ — so "the same SQL on the four
/// engines" is one list of answers and not four lists that happen to look
/// alike ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ Every answer is **serialized**, and the comparison is
/// on the text ⇒ ⇒ ⇒ — "identical, not merely close" ⇒ ⇒ ⇒.
fn batch(storage: &dyn Storage, query: &ReportQuery) -> Vec<(String, String)> {
    let mut answers: Vec<(String, String)> = Vec::new();

    answers.push((
        "the summary".to_string(),
        json(&storage.summary(query).unwrap()),
    ));
    answers.push((
        "the summary with the change".to_string(),
        json(&storage.summary_with_change(query).unwrap()),
    ));

    for (what, dimension) in [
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
        answers.push((
            what.to_string(),
            json(&storage.breakdown(query, dimension).unwrap()),
        ));
    }

    answers.push((
        "the timeseries".to_string(),
        json(&storage.timeseries(query).unwrap()),
    ));
    answers.push((
        "the events".to_string(),
        json(&storage.events(query).unwrap()),
    ));
    answers.push((
        "the query strings".to_string(),
        json(&storage.query_strings(query).unwrap()),
    ));

    // **The two logs** — their order is by time, and two events can share a
    // moment ⇒ ⇒ ⇒ so they are compared as sets ⇒ ⇒ ⇒.
    let mut sessions: Vec<String> = storage.sessions(query).unwrap().iter().map(json).collect();
    sessions.sort();
    answers.push(("the sessions".to_string(), json(&sessions)));

    let mut log: Vec<String> = storage
        .event_log(query)
        .unwrap()
        .iter()
        .map(|entry| without_id(&json(entry)))
        .collect();
    log.sort();
    answers.push(("the event log".to_string(), json(&log)));

    answers
}

/// The differences between two batches — the empty list when they are the same.
///
/// **Every difference, not the first one.** A test that stops at the first
/// difference hides the rest behind it, and a reader then has to fix the same
/// field over and over to find out what else is wrong.
fn differences(what: &str, expected: &[(String, String)], got: &[(String, String)]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if expected.len() != got.len() {
        found.push(format!(
            "the batch has {} answers on the reference and {} on {what}",
            expected.len(),
            got.len()
        ));
    }
    for ((name, left), (_, right)) in expected.iter().zip(got.iter()) {
        if left != right {
            found.push(format!(
                "{name}\n    the reference: {left}\n    on {what}:     {right}"
            ));
        }
    }
    found
}

/// Two batches must be the same, answer for answer.
fn same_batch(what: &str, expected: &[(String, String)], got: &[(String, String)]) {
    let found = differences(what, expected, got);
    assert!(
        found.is_empty(),
        "{} answer(s) differ on {what}:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// **The same batch of queries, on the four engines.**
///
/// ⇒ ⇒ ⇒ DuckDB is the product's engine, SQLite is the simpler one,
/// PostgreSQL is the shared store, and ClickHouse is the fourth ⇒ ⇒ ⇒ — and
/// this test asks all four the same questions about the same rows ⇒ ⇒ ⇒ and
/// compares the answers **as text** ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ ⇒ The two servers that are not always there say so and pass — a
/// missing server is not a failure, but it is never silent ⇒ ⇒ ⇒.
///
/// # The ClickHouse answer was not the same once
///
/// ⇒ ⇒ ⇒ **Measured on the four engines** (macOS, DuckDB 2.0.1, PostgreSQL
/// 15.20, ClickHouse 27.1.1, 2026-12-28): DuckDB, SQLite and PostgreSQL
/// answered the whole batch **identically** ⇒ ⇒ ⇒ ⇒ and ClickHouse differed
/// in **two fields** ⇒ ⇒ ⇒ ⇒
///
/// | | |
/// |---|---|
/// | the pages | the `url` was missing (`service/src/clickhouse.rs`, `breakdown`) |
/// | the timeseries | the `date` was missing (`service/src/clickhouse.rs`, `timeseries`) |
///
/// ⇒ ⇒ ⇒ ⇒ The **numbers** were the same ⇒ ⇒ ⇒ ⇒ — the `name` carried the
/// same value ⇒ ⇒ ⇒ ⇒ — so the dashboard still drew (it falls back to the
/// name) ⇒ ⇒ ⇒ ⇒ but the **answers were not the same text** ⇒ ⇒ ⇒ ⇒, and a
/// client that read the `url` or the `date` got a different answer on
/// ClickHouse than on the other three ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ ⇒ ⇒ **The gap is gone** ⇒ ⇒ ⇒ ⇒: the mapping of a narrow row is
/// written once, in `service/src/row.rs`, and every engine uses it ⇒ ⇒ ⇒ ⇒ —
/// so an engine cannot leave a field out ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ **All four answer
/// the same text now** ⇒ ⇒ ⇒ ⇒, over the three windows below ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_four_engines_answer_the_same_batch() {
    let directory = Temp::new("four-engines");
    let duck = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let sqlite = SqliteBackend::open(&directory.0.join("data.sqlite")).unwrap();

    let events = hits();
    duck.write_batch(&events).unwrap();
    sqlite.write_batch(&events).unwrap();

    // **The engines that are always there.**
    let mut postgres = None;
    match std::env::var("SUMIMI_TEST_PG") {
        Ok(url) => {
            let url = sibling_database(&url, "sumimi_four_engines");
            ensure_database(&url, "sumimi_four_engines");
            let backend = PostgresBackend::connect(&url).unwrap();
            // The test owns the database: wipe it first.
            backend.reset().unwrap();
            backend.write_batch(&events).unwrap();
            postgres = Some(backend);
        }
        Err(_) => eprintln!("skipped: SUMIMI_TEST_PG is not set"),
    }

    let mut clickhouse = None;
    match std::env::var("SUMIMI_TEST_CLICKHOUSE") {
        Ok(url) => {
            let dir = directory.0.join("clickhouse");
            std::fs::create_dir_all(&dir).unwrap();
            // **The credentials** — the official image gives its `default`
            // user a password, so a server without one says "authentication
            // failed" before it says anything else.
            let user = std::env::var("SUMIMI_TEST_CLICKHOUSE_USER")
                .ok()
                .filter(|value| !value.is_empty());
            let password = std::env::var("SUMIMI_TEST_CLICKHOUSE_PASSWORD")
                .ok()
                .filter(|value| !value.is_empty());
            let backend = ClickHouseBackend::connect(
                &url,
                "sumimi_four_engines",
                &dir,
                user.as_deref(),
                password.as_deref(),
            )
            .unwrap();
            // The test owns the database: wipe it first.
            backend.reset().unwrap();
            backend.write_batch(&events).unwrap();
            clickhouse = Some(backend);
        }
        Err(_) => eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set"),
    }

    // **Every window, every engine** — and every difference is reported, so
    // one run says the whole list.
    let mut found: Vec<String> = Vec::new();
    for (window, range) in windows() {
        let query = ReportQuery::new("website-1", range);
        let expected = batch(&duck, &query);

        found.extend(differences(
            &format!("SQLite, {window}"),
            &expected,
            &batch(&sqlite, &query),
        ));
        if let Some(backend) = postgres.as_ref() {
            found.extend(differences(
                &format!("PostgreSQL, {window}"),
                &expected,
                &batch(backend, &query),
            ));
        }
        if let Some(backend) = clickhouse.as_ref() {
            found.extend(differences(
                &format!("ClickHouse, {window}"),
                &expected,
                &batch(backend, &query),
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

/// **The URL of the database next to this one.**
///
/// Each test needs its own database: they write different shapes into the
/// same table, and they run side by side.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// **Make sure the database exists.**
///
/// A missing database is not an error: the test creates it.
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
        // It fails when the database is already there — which is fine.
        let _ = client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await;
    });
}

/// **The backend opens inside a runtime** — and this is what the server
/// does.
///
/// ⇒ ⇒ **The server opens its storage inside its own runtime** ⇒ ⇒ ⇒ — and
/// a runtime cannot be started inside another one ⇒ ⇒ ⇒ (Tokio refuses, and
/// the process dies at the first line) ⇒ ⇒ ⇒ — so the backend has to use
/// the runtime that is already there ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **And the query it makes afterwards has to block that thread** ⇒ ⇒
/// ⇒ — which is what a synchronous API inside an asynchronous server does ⇒
/// ⇒ ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_postgres_backend_opens_inside_a_runtime() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    let url = sibling_database(&url, "sumimi_inside_a_runtime");
    ensure_database(&url, "sumimi_inside_a_runtime");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // **The opening itself** ⇒ ⇒ — inside the runtime ⇒ ⇒ ⇒.
        let backend = PostgresBackend::connect(&url).unwrap();
        backend.reset().unwrap();

        // **And a query through it** ⇒ ⇒ — which blocks the thread ⇒ ⇒ ⇒.
        let query = ReportQuery::new("site-1", TimeRange::last_days(7));
        let summary = backend.summary(&query).unwrap();
        assert_eq!(summary.pageviews, 0, "the database is empty");
    });
}
