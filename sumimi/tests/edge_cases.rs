//! The edge cases, checked on every backend.
//!
//! The conformance suite proves the backends agree on **ordinary** traffic. This
//! one is about the corners:
//!
//! * an empty database — every report, on an empty table;
//! * a single hit;
//! * a session whose events **straddle the window** — half in, half out;
//! * a hit exactly on the window's edges (the window is half open: the start
//!   counts, the end does not);
//! * every optional field empty;
//! * unicode, an emoji and a very long value;
//! * a custom event next to a page view;
//! * one visitor with two sessions.
//!
//! The expectations are written out by hand, in plain numbers — not computed by
//! the code under test. That is the only way an edge case is worth testing: if
//! the expectation came from the implementation, it would agree with whatever
//! the implementation does.
//!
//! The same checks run on DuckDB, SQLite and PostgreSQL.

use std::path::PathBuf;

use sumimi::service::postgres::PostgresBackend;
use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::models::{Hit, HitKind};
use sumimi::service::testing::HitBuilder;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};

/// The window every check uses: the last hour of a fixed day.
fn window() -> TimeRange {
    let end = chrono::DateTime::from_timestamp(1_767_225_600, 0)
        .map(|d| d.naive_utc())
        .unwrap();
    TimeRange {
        start: end - chrono::Duration::hours(1),
        end,
    }
}

/// The moment the window ends.
fn now() -> chrono::NaiveDateTime {
    window().end
}

/// A hit with the fields the checks care about.
fn hit(session: &str, visitor: &str, offset_seconds: i64, url: &str) -> Hit {
    HitBuilder::new("w1", session, visitor)
        .at(now() - chrono::Duration::seconds(offset_seconds))
        .url(url)
        .build()
}

/// Run the checks against one backend.
///
/// The backend is **fresh**: the checks build their own data on it.
fn check(storage: &dyn Storage) {
    // ------------------------------------------------------------------
    // An empty database
    // ------------------------------------------------------------------
    storage
        .create_website("Edge", Some("edge.example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap();
    let empty = ReportQuery::new("w1", window());

    let summary = storage.summary_with_change(&empty).unwrap();
    assert_eq!(summary.pageviews.value, 0, "no page views");
    assert_eq!(summary.visitors.value, 0, "no visitors");
    assert_eq!(summary.views.value, 0, "no sessions");
    assert_eq!(summary.bounces.value, 0, "no bounces");
    assert_eq!(summary.visit_duration.value, 0, "no duration");

    for dimension in Dimension::all() {
        assert!(
            storage.breakdown(&empty, dimension).unwrap().is_empty(),
            "the {dimension:?} breakdown of an empty database is empty"
        );
    }
    assert!(storage.timeseries(&empty).unwrap().is_empty());
    assert!(storage.sessions(&empty).unwrap().is_empty());
    assert!(storage.event_log(&empty).unwrap().is_empty());
    assert!(storage.events(&empty).unwrap().is_empty());

    // ------------------------------------------------------------------
    // The data
    // ------------------------------------------------------------------
    let hits = vec![
        // A session of two page views, both inside the window.
        hit("s1", "v1", 3000, "/one"),
        hit("s1", "v1", 2000, "/two"),
        // A session that **straddles** the window: the first hit is inside,
        // the second is outside (before the window starts).
        hit("s2", "v1", 100, "/three"),
        hit("s2", "v1", 7200, "/four"),
        // A session of one page view, exactly on the window's start edge.
        hit("s3", "v2", 3600, "/five"),
        // A session of one page view, exactly on the window's end edge —
        // the end is **exclusive**, so this one is outside.
        hit("s4", "v2", 0, "/six"),
        // A custom event.
        {
            let mut event = hit("s5", "v3", 500, "/seven");
            event.kind = HitKind::Event;
            event.name = Some("signup".to_string());
            event
        },
        // One hit with every optional field empty.
        {
            let mut bare = hit("s6", "v3", 600, "/eight");
            bare.referrer = None;
            bare.browser = None;
            bare.region = None;
            bare.title = None;
            bare
        },
        // Unicode, an emoji and a very long value.
        {
            let mut odd = hit("s7", "v4", 700, "/中文/页面/🐱");
            odd.title = Some("标题 with an emoji 🐱 and an em dash —".to_string());
            odd.url_query = Some(format!("q={}", "x".repeat(600)));
            odd
        },
    ];
    storage.write_batch(&hits).unwrap();

    // ------------------------------------------------------------------
    // The numbers
    // ------------------------------------------------------------------
    let query = ReportQuery::new("w1", window());
    let summary = storage.summary_with_change(&query).unwrap();

    // Inside the window (the last hour, the end exclusive):
    //   s1: two page views     s2: one (the other is before the window)
    //   s3: one (on the start) s5: one (**the custom event**)
    //   s6: one                s7: one
    // s4 is exactly on the end, so it is outside.
    //
    // The **page views** leave the custom event out (the reference
    // implementation does the same), so there are six of them.
    assert_eq!(
        summary.pageviews.value, 6,
        "six page views: the custom event is not one"
    );
    // The visitors and the visits are counted over the **page views** — the
    // same rule the reference implementation uses (since v12): a visitor that
    // only fired a custom event is not a visitor, and the visit it was in is
    // not a visit.
    //
    // ⇒ ⇒ v3 is still a visitor (s6 gave it a page view), but **s5 is not a
    // visit** — it has no page view at all.
    assert_eq!(
        summary.visitors.value, 4,
        "four visitors: v1, v2, v3, v4"
    );
    assert_eq!(
        summary.views.value, 5,
        "five visits: s1, s2, s3, s6, s7 — s5 only fired a custom event"
    );
    // Every visit but s1 has a single page view in the window — and s5, which
    // only fired a custom event, is not a visit at all: it is not a bounce
    // either.
    assert_eq!(summary.bounces.value, 4, "four sessions bounced");

    // The breakdowns.
    let pages = storage.breakdown(&query, Dimension::Url).unwrap();
    let page_names: Vec<&str> = pages.iter().map(|row| row.name.as_str()).collect();
    // Every page was visited once, so the order is the name order: the
    // breakdown is "most visited first, then by name".
    assert_eq!(
        page_names,
        vec!["/eight", "/five", "/one", "/three", "/two", "/中文/页面/🐱"],
        "the pages, most visited first — the custom event's page is not one"
    );
    assert!(pages.iter().all(|row| row.value == 1), "each page once");

    // The time series: the window is one hour, so it buckets by hour.
    let series = storage.timeseries(&query).unwrap();
    assert_eq!(series.len(), 1, "one hour, one bucket");
    assert_eq!(series[0].value, 6, "six page views in the bucket");

    // The session log: the newest session first.
    let sessions = storage.sessions(&query).unwrap();
    assert_eq!(sessions.len(), 6, "six sessions in the log");
    assert!(
        sessions.windows(2).all(|pair| pair[0].created_at >= pair[1].created_at),
        "the session log is newest first"
    );

    // The session of two page views keeps both of them.
    let two_views = sessions
        .iter()
        .find(|session| session.views == 2)
        .expect("the session with two page views");
    assert_eq!(two_views.url.as_deref(), Some("/two"), "the last page");
    assert_eq!(
        two_views.entry_url.as_deref(),
        Some("/one"),
        "the first page is the entry"
    );

    // The session that straddles the window shows only what is inside it.
    let straddling = sessions
        .iter()
        .find(|session| session.url.as_deref() == Some("/three"))
        .expect("the straddling session");
    assert_eq!(
        straddling.views, 1,
        "only the hit inside the window counts"
    );
    assert_eq!(straddling.entry_url.as_deref(), Some("/three"));

    // The event log.
    let log = storage.event_log(&query).unwrap();
    assert_eq!(log.len(), 7, "seven rows in the event log");
    assert!(
        log.windows(2).all(|pair| pair[0].created_at >= pair[1].created_at),
        "the event log is newest first"
    );

    // The custom event is in the log, with its name.
    assert!(
        log.iter().any(|row| row.name.as_deref() == Some("signup")),
        "the custom event is in the log"
    );

    // The unicode survived.
    assert!(
        log.iter()
            .any(|row| row.url.as_deref() == Some("/中文/页面/🐱")),
        "the unicode url survived"
    );
}

/// The DuckDB backend.
#[test]
fn duckdb_handles_the_edge_cases() {
    let path = temp_path("duckdb");
    let db = sumimi::service::pool::Db::open(&path, "256MB").unwrap();
    check(&db);
}

/// The SQLite backend.
#[test]
fn sqlite_handles_the_edge_cases() {
    let path = temp_path("sqlite");
    let backend = SqliteBackend::open(&path).unwrap();
    check(&backend);
}

/// The PostgreSQL backend.
#[test]
fn postgres_handles_the_edge_cases() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };

    let backend = PostgresBackend::connect(&url).unwrap();
    backend.reset().unwrap();
    check(&backend);
}

/// The ClickHouse backend.
#[test]
fn clickhouse_handles_the_edge_cases() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };

    let dir = std::env::temp_dir().join(format!("sumimi-edge-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = ClickHouseBackend::connect(&url, "sumimi_edge", &dir, None, None).unwrap();
    backend.reset().unwrap();
    check(&backend);
}

/// A unique temporary database path.
fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-edge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.data")
}
