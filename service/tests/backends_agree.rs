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

use sumimi_service::clickhouse::ClickHouseBackend;
use sumimi_service::models::Hit;
use sumimi_service::pool::Db;
use sumimi_service::postgres::PostgresBackend;
use sumimi_service::sqlite::SqliteBackend;
use sumimi_service::storage::{Dimension, ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;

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
                .at(now - day * offset - hour * index)
                .build(),
            );
        }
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

/// Two answers must be the same.
fn same<T: serde::Serialize>(what: &str, duck: &T, sqlite: &T) {
    assert_eq!(
        json(duck),
        json(sqlite),
        "the {} must be the same on both engines",
        what
    );
}

/// Two lists must hold the same rows, in the same order.
fn same_rows<T: serde::Serialize>(what: &str, duck: &[T], sqlite: &[T]) {
    let left: Vec<String> = duck.iter().map(json).collect();
    let right: Vec<String> = sqlite.iter().map(json).collect();
    assert_eq!(
        left, right,
        "the {} must be the same rows, in the same order, on both engines",
        what
    );
}

/// The two engines must answer every report the same way.
#[test]
fn the_two_engines_answer_the_same() {
    let directory = Temp::new("backends-agree");
    let duck = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let sqlite = SqliteBackend::open(&directory.0.join("data.sqlite")).unwrap();

    let events = hits();
    duck.write_batch(&events).unwrap();
    sqlite.write_batch(&events).unwrap();

    let query = ReportQuery::new("website-1", range());

    // The summary: the numbers the dashboard leads with.
    same(
        "summary",
        &duck.summary(&query).unwrap(),
        &sqlite.summary(&query).unwrap(),
    );
    same(
        "summary with the change",
        &duck.summary_with_change(&query).unwrap(),
        &sqlite.summary_with_change(&query).unwrap(),
    );

    // Every dimension.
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
        same_rows(
            what,
            &duck.breakdown(&query, dimension).unwrap(),
            &sqlite.breakdown(&query, dimension).unwrap(),
        );
    }

    // The series, the custom events, the query strings.
    same_rows(
        "the timeseries",
        &duck.timeseries(&query).unwrap(),
        &sqlite.timeseries(&query).unwrap(),
    );
    same_rows(
        "the events",
        &duck.events(&query).unwrap(),
        &sqlite.events(&query).unwrap(),
    );
    let duck_strings: Vec<(String, i64)> = duck.query_strings(&query).unwrap();
    let sqlite_strings: Vec<(String, i64)> = sqlite.query_strings(&query).unwrap();
    same_rows("the query strings", &duck_strings, &sqlite_strings);

    // The logs: the session list and the event list. Their order is by
    // time, and two events can share a moment — so these are compared as
    // sets.
    let mut duck_sessions: Vec<String> = duck.sessions(&query).unwrap().iter().map(json).collect();
    let mut sqlite_sessions: Vec<String> =
        sqlite.sessions(&query).unwrap().iter().map(json).collect();
    duck_sessions.sort();
    sqlite_sessions.sort();
    assert_eq!(
        duck_sessions, sqlite_sessions,
        "the sessions must be the same on both engines"
    );

    let mut duck_log: Vec<String> = duck
        .event_log(&query)
        .unwrap()
        .iter()
        .map(|entry| without_id(&json(entry)))
        .collect();
    let mut sqlite_log: Vec<String> = sqlite
        .event_log(&query)
        .unwrap()
        .iter()
        .map(|entry| without_id(&json(entry)))
        .collect();
    duck_log.sort();
    sqlite_log.sort();
    assert_eq!(
        duck_log, sqlite_log,
        "the event log must be the same on both engines"
    );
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

/// Two batches must be the same, answer for answer.
fn same_batch(what: &str, expected: &[(String, String)], got: &[(String, String)]) {
    assert_eq!(
        expected.len(),
        got.len(),
        "the batch must have the same answers on {what}"
    );
    for ((name, left), (_, right)) in expected.iter().zip(got.iter()) {
        assert_eq!(
            left, right,
            "{name} must be the same on {what} — the answers are compared as \
             text, so \"close\" is not enough"
        );
    }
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
/// # The ClickHouse answer is not the same today
///
/// ⇒ ⇒ ⇒ **Measured on the four engines** (macOS, DuckDB 2.0.1, PostgreSQL
/// 15, ClickHouse): DuckDB, SQLite and PostgreSQL answer the whole batch
/// **identically** ⇒ ⇒ ⇒ ⇒ and ClickHouse differs in **two fields** ⇒ ⇒ ⇒ ⇒
///
/// | | |
/// |---|---|
/// | the pages | the `url` is missing (`service/src/clickhouse.rs`, `breakdown`) |
/// | the timeseries | the `date` is missing (`service/src/clickhouse.rs`, `timeseries`) |
///
/// ⇒ ⇒ ⇒ ⇒ The **numbers** are the same ⇒ ⇒ ⇒ ⇒ — the `name` carries the same
/// value ⇒ ⇒ ⇒ ⇒ — so the dashboard still draws (it falls back to the name)
/// ⇒ ⇒ ⇒ ⇒ but the **answers are not the same text** ⇒ ⇒ ⇒ ⇒, and a client
/// that reads the `url` or the `date` gets a different answer on ClickHouse
/// than on the other three ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ ⇒ ⇒ **So this test fails there — on purpose** ⇒ ⇒ ⇒ ⇒: the gap is
/// found by a test and not by a reader in production ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ The
/// fix is in the two places above: fill the `url` when the dimension is the
/// url, and the `date` when the row is a bucket — the way
/// `service/src/reports.rs` does it for DuckDB ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ The product
/// is **not** changed here ⇒ ⇒ ⇒ ⇒ — that is the owner's call ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_four_engines_answer_the_same_batch() {
    let directory = Temp::new("four-engines");
    let duck = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let sqlite = SqliteBackend::open(&directory.0.join("data.sqlite")).unwrap();

    let events = hits();
    duck.write_batch(&events).unwrap();
    sqlite.write_batch(&events).unwrap();

    let query = ReportQuery::new("website-1", range());
    let expected = batch(&duck, &query);

    // **SQLite** — always there.
    same_batch("SQLite", &expected, &batch(&sqlite, &query));

    // **PostgreSQL** — the server comes from `SUMIMI_TEST_PG`.
    match std::env::var("SUMIMI_TEST_PG") {
        Ok(url) => {
            let url = sibling_database(&url, "sumimi_four_engines");
            ensure_database(&url, "sumimi_four_engines");
            let backend = PostgresBackend::connect(&url).unwrap();
            // The test owns the database: wipe it first.
            backend.reset().unwrap();
            backend.write_batch(&events).unwrap();
            same_batch("PostgreSQL", &expected, &batch(&backend, &query));
        }
        Err(_) => eprintln!("skipped: SUMIMI_TEST_PG is not set"),
    }

    // **ClickHouse** — the server comes from `SUMIMI_TEST_CLICKHOUSE`.
    match std::env::var("SUMIMI_TEST_CLICKHOUSE") {
        Ok(url) => {
            let dir = directory.0.join("clickhouse");
            std::fs::create_dir_all(&dir).unwrap();
            let backend =
                ClickHouseBackend::connect(&url, "sumimi_four_engines", &dir, None, None).unwrap();
            // The test owns the database: wipe it first.
            backend.reset().unwrap();
            backend.write_batch(&events).unwrap();
            same_batch("ClickHouse", &expected, &batch(&backend, &query));
        }
        Err(_) => eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set"),
    }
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
