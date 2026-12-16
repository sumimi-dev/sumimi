//! The write path's **two strategies**.
//!
//! Both must write the same rows — the difference is **how the batch is cut**:
//!
//! * **streaming** — one queue, one batch, all the sites mixed;
//! * **batched** — one bucket per site, one deadline per site.
//!
//! The batched one exists because the throughput depends on the rows **per
//! site per write** (measured 2026-11-30): with many sites, the streaming
//! strategy's global batch leaves each site with a fraction of its rows.

use std::sync::Arc;
use std::time::Duration;

use sumimi_service::pool::Db;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;
use sumimi_service::writer::batched::Batched;
use sumimi_service::writer::streaming::Streaming;
use sumimi_service::writer::Writer;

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

/// Wait until the writer has flushed at least once.
fn wait_for_a_flush(writer: &Writer) {
    for _ in 0..200 {
        if writer.flushes() > 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the writer did not flush");
}

/// Write the hits of three sites and check that they are all there.
async fn write_and_count(
    strategy: Arc<dyn sumimi_service::writer::Strategy>,
    hits: usize,
) -> (u64, u64) {
    let directory = Temp::new("strategies");
    let db = Arc::new(Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap());
    let mut sites = Vec::new();
    for name in ["one", "two", "three"] {
        sites.push(
            db.create_website(name, None, 0, None,sumimi_service::db::NO_ORG)
                .unwrap()
                .id,
        );
    }

    let (writer, handle) = Writer::spawn_with_strategy(db.clone(), strategy, 1_000);
    for index in 0..hits {
        let site = &sites[index % sites.len()];
        let hit = HitBuilder::new(site, &format!("session-{index}"), &format!("visitor-{index}"))
            .url("/a")
            .at(chrono::Utc::now().naive_utc() - chrono::Duration::minutes(1))
            .build();
        assert!(writer.push(hit), "the hit should have been taken");
    }
    wait_for_a_flush(&writer);

    // **The rows are in the hot table** — the reports see them.
    let query = ReportQuery::new(&sites[0], TimeRange::last_days(7));
    let summary = db.summary(&query).unwrap();

    // **The writer is stopped** — the test's runtime waits for it, and it
    // only leaves when it is told to.
    writer.shutdown();
    handle.await.expect("the writer thread should have finished");

    (summary.pageviews as u64, writer.flushes())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_streaming_strategy_writes_the_rows() {
    let (pageviews, flushes) = write_and_count(
        Arc::new(Streaming::new(10_000, 1_000, Duration::from_millis(50))),
        30,
    )
    .await;
    assert_eq!(pageviews, 10, "the first site's ten rows should be there");
    assert!(flushes >= 1, "the writer should have flushed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_batched_strategy_writes_the_rows() {
    let (pageviews, flushes) = write_and_count(
        Arc::new(Batched::new(10_000, 10, Duration::from_millis(50))),
        30,
    )
    .await;
    assert_eq!(pageviews, 10, "the first site's ten rows should be there");
    assert!(flushes >= 1, "the writer should have flushed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_batched_strategy_waits_for_its_delay() {
    // **The delay is a knob** — with a long one the rows stay in the buckets.
    let directory = Temp::new("strategies-delay");
    let db = Arc::new(Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap());
    let site = db.create_website("one", None, 0, None,sumimi_service::db::NO_ORG).unwrap();

    let strategy = Arc::new(Batched::new(10_000, 1_000, Duration::from_secs(30)));
    let (writer, handle) = Writer::spawn_with_strategy(db.clone(), strategy, 1_000);
    let hit = HitBuilder::new(&site.id, "session-1", "visitor-1")
        .url("/a")
        .at(chrono::Utc::now().naive_utc() - chrono::Duration::minutes(1))
        .build();
    writer.push(hit);

    // **Nothing is written yet** — the site's oldest row is not old enough.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(writer.flushes(), 0, "the delay should hold the rows back");
    assert_eq!(writer.queued(), 1, "the row is waiting in its bucket");

    // **And the writer can be stopped** — the row is written on the way out.
    writer.shutdown();
    for _ in 0..200 {
        if writer.flushes() > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(writer.flushes() > 0, "the shutdown should flush what is left");
    handle.await.expect("the writer thread should have finished");
}
