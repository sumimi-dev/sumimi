//! The lifecycle: what happens to the data that is written, aged and removed.
//!
//! The conformance suite proves the backends agree on the **reports**. This one
//! is about the paths that **destroy** things — and a bug there is a bug that
//! loses a site owner's data:
//!
//! * the **retention** — `prune` drops what is older than the website's window;
//! * `delete_before` — the archival job's cut-off;
//! * `erase` — deleting a website takes its data with it, and only its data;
//! * the **revenue** — written, read back, and filtered by the window;
//! * the **website** itself — created, changed, deleted.
//!
//! The same checks run on DuckDB, SQLite and PostgreSQL.

use std::path::PathBuf;

use sumimi::service::postgres::PostgresBackend;
use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::models::{Hit, Revenue};
use sumimi::service::testing::HitBuilder;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::{ReportQuery, Storage, TimeRange};

/// How many rows a website holds.
///
/// The count comes through the trait — the event log of the whole history — so
/// the same code works on all three engines.
fn count(storage: &dyn Storage, website: &str) -> i64 {
    let mut query = ReportQuery::new(website, all_time());
    query.limit = 1000;
    storage.event_log(&query).map(|rows| rows.len() as i64).unwrap_or(0)
}

/// The window that holds everything.
fn all_time() -> TimeRange {
    TimeRange {
        start: chrono::DateTime::from_timestamp(0, 0)
            .map(|d| d.naive_utc())
            .unwrap_or_default(),
        end: chrono::DateTime::from_timestamp(4_000_000_000, 0)
            .map(|d| d.naive_utc())
            .unwrap_or_default(),
    }
}

/// A hit at a given number of days ago.
fn hit(website: &str, session: &str, days_ago: i64) -> Hit {
    HitBuilder::new(website, session, &format!("v-{session}"))
        .at(chrono::Utc::now().naive_utc() - chrono::Duration::days(days_ago))
        .url(format!("/{session}"))
        .build()
}

/// Run the checks against one backend.
fn check(storage: &dyn Storage) {
    // Two websites: one keeps everything, the other keeps 30 days.
    let forever = storage
        .create_website("Forever", Some("forever.example.com"), 0, None,sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let thirty = storage
        .create_website("Thirty", Some("thirty.example.com"), 30, None,sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    // Old and new rows on both.
    let mut hits = Vec::new();
    for (website, tag) in [(&forever, "a"), (&thirty, "b")] {
        for days_ago in [100, 60, 10, 1] {
            hits.push(hit(website, &format!("{tag}-{days_ago}"), days_ago));
        }
    }
    storage.write_batch(&hits).unwrap();

    assert_eq!(count(storage, &forever), 4, "four rows on the first site");
    assert_eq!(count(storage, &thirty), 4, "four rows on the second site");

    // --- the retention ---
    let (events, _revenue) = storage.prune(Some(&thirty), 0).unwrap();
    assert_eq!(events, 2, "two rows were older than thirty days");
    assert_eq!(count(storage, &thirty), 2, "the old rows are gone");
    assert_eq!(
        count(storage, &forever),
        4,
        "the site without a retention window keeps everything"
    );

    // --- the archival cut-off ---
    let (events, _revenue) = storage
        .delete_before(chrono::Utc::now().naive_utc() - chrono::Duration::days(30), None)
        .unwrap();
    // The old rows of the first site: the two that are 100 and 60 days old.
    // (The second site's old rows were already pruned.)
    assert_eq!(events, 2, "two rows were older than thirty days");
    assert_eq!(count(storage, &forever), 2, "the old rows of every site are gone");
    assert_eq!(count(storage, &thirty), 2, "on both sites");

    // --- the revenue ---
    let records = vec![
        Revenue {
            website_id: forever.clone(),
            visit_id: Some(sumimi::service::session::client_session_id("a-1")),
            event_id: None,
            event_name: Some("carbon".to_string()),
            currency: "USD".to_string(),
            revenue: 12.5,
            created_at: chrono::Utc::now().naive_utc() - chrono::Duration::days(1),
        },
        Revenue {
            website_id: forever.clone(),
            visit_id: None,
            event_id: None,
            event_name: Some("adsense".to_string()),
            currency: "USD".to_string(),
            revenue: 3.25,
            created_at: chrono::Utc::now().naive_utc() - chrono::Duration::days(100),
        },
    ];
    storage.write_revenue(&records).unwrap();

    let recent = storage
        .revenue(&ReportQuery::new(
            &forever,
            TimeRange {
                start: chrono::Utc::now().naive_utc() - chrono::Duration::days(30),
                end: chrono::Utc::now().naive_utc(),
            },
        ))
        .unwrap();
    assert_eq!(recent.len(), 1, "only the recent revenue is in the window");
    assert_eq!(recent[0].revenue, 12.5);
    assert_eq!(recent[0].currency, "USD");

    let everything = storage
        .revenue(&ReportQuery::new(&forever, all_time()))
        .unwrap();
    assert_eq!(everything.len(), 2, "both revenue records are there");

    // --- erasing a website ---
    // The two rows, the two revenue records and the website itself.
    let removed = storage.erase(&forever).unwrap();
    assert_eq!(removed, 5, "everything of the erased site is gone");
    assert_eq!(count(storage, &forever), 0, "the site has no rows left");
    assert_eq!(
        count(storage, &thirty),
        2,
        "the other site is untouched"
    );
    assert!(
        storage.website(&forever).unwrap().is_none(),
        "the website itself is gone"
    );
    assert!(
        storage.website(&thirty).unwrap().is_some(),
        "the other website is still there"
    );

    // --- the website itself ---
    let website = storage
        .create_website("Third", Some("third.example.com"), 7, Some("CF-IPCountry"),sumimi::service::db::NO_ORG)
        .unwrap();
    assert_eq!(website.retention_days, 7);
    assert_eq!(website.region_header.as_deref(), Some("CF-IPCountry"));

    let updated = storage
        .update_website(
            &website.id,
            &sumimi::service::storage::WebsitePatch {
                name: Some("Third renamed".to_string()),
                domain: Some("THIRD.example.com".to_string()),
                retention_days: Some(14),
                region_header: None,
                settings: None,
            },
        )
        .unwrap();
    assert_eq!(updated.name, "Third renamed");
    assert_eq!(
        updated.domain.as_deref(),
        Some("third.example.com"),
        "the domain is lowercased"
    );
    assert_eq!(updated.retention_days, 14);
    assert_eq!(
        updated.region_header.as_deref(),
        Some("CF-IPCountry"),
        "a field that was not changed stays"
    );

    assert!(
        storage.delete_website(&website.id).unwrap(),
        "the website is deleted"
    );
    assert!(storage.website(&website.id).unwrap().is_none());

    // Deleting it **twice** must say "it is not there" — not fail.
    //
    // ⇒ ⇒ The question is asked **before** the facts are touched: the site
    // that is not there has no file either, so asking about the row is the
    // only way to answer without reaching for a file that is gone.
    assert!(
        !storage.delete_website(&website.id).unwrap(),
        "deleting it twice says so"
    );
    assert!(
        storage.website(&website.id).unwrap().is_none(),
        "the site is gone"
    );
}

/// The DuckDB backend.
#[test]
fn duckdb_handles_the_lifecycle() {
    let path = temp_path("duckdb");
    let db = sumimi::service::pool::Db::open(&path, "256MB").unwrap();
    check(&db);
}

/// The SQLite backend.
#[test]
fn sqlite_handles_the_lifecycle() {
    let path = temp_path("sqlite");
    let backend = SqliteBackend::open(&path).unwrap();
    check(&backend);
}

/// The PostgreSQL backend.
#[test]
fn postgres_handles_the_lifecycle() {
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
fn clickhouse_handles_the_lifecycle() {
    let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
        return;
    };

    let dir = std::env::temp_dir().join(format!("sumimi-lifecycle-ch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let backend = ClickHouseBackend::connect(&url, "sumimi_lifecycle", &dir, None, None).unwrap();
    backend.reset().unwrap();
    check(&backend);
}

/// A unique temporary database path.
fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-lifecycle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.data")
}
