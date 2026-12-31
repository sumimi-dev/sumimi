//! **The four engines, on the same workload.**
//!
//! One engine per process, so the numbers are that engine's alone:
//!
//! ```bash
//! cargo run --release --example bench_engines -p sumimi-service -- duckdb 1000000
//! cargo run --release --example bench_engines -p sumimi-service -- sqlite 1000000
//! SUMIMI_TEST_PG=postgres://… cargo run --release --example bench_engines -p sumimi-service -- postgres 1000000
//! SUMIMI_TEST_CLICKHOUSE=http://… cargo run --release --example bench_engines -p sumimi-service -- clickhouse 1000000
//! ```
//!
//! The same hits go through the same [`Storage`] trait ⇒ ⇒ the write is the
//! product's own write path, and the queries are the dashboard's own queries
//! (the shared statements, see [`sumimi::service::query`]).
//!
//! What it reports: the wall time of the write, the wall time of the summary
//! and of the breakdown, and **the bytes on the disk** — the same measure for
//! every engine (the file for the two file engines, the tables' own size for
//! the two server engines).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use sumimi::service::models::Hit;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};

/// The website the traffic belongs to.
const SITE: &str = "website-1";

/// **The hits** — `count` of them, spread over ninety days.
fn hits(count: i64) -> Vec<Hit> {
    let start = chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .map(|d| d.naive_utc())
        .unwrap();
    (0..count)
        .map(|index| {
            let session = index / 3;
            let visitor = index / 9;
            sumimi::service::testing::HitBuilder::new(
                SITE,
                &format!("session-{session}"),
                &format!("visitor-{visitor}"),
            )
            .at(start + chrono::Duration::seconds(index % (90 * 86_400)))
            .url(format!("/page-{}", index % 50))
            .referrer("news.ycombinator.com")
            .browser("Chrome")
            .os("macOS")
            .region("DE")
            .city("Berlin")
            .build()
        })
        .collect()
}

/// **The window** — the whole history.
fn window() -> TimeRange {
    TimeRange {
        start: chrono::DateTime::from_timestamp(0, 0)
            .map(|d| d.naive_utc())
            .unwrap(),
        end: chrono::DateTime::from_timestamp(2_000_000_000, 0)
            .map(|d| d.naive_utc())
            .unwrap(),
    }
}

/// Open an engine by name.
fn open(name: &str) -> (Arc<dyn Storage>, PathBuf) {
    let directory = std::env::temp_dir().join(format!("sumimi-bench-{name}"));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    match name {
        "duckdb" => {
            let path = directory.join("data.duckdb");
            let db = sumimi::service::pool::Db::open(&path, "256MB").unwrap();
            (Arc::new(db) as Arc<dyn Storage>, directory)
        }
        "sqlite" => {
            let path = directory.join("data.sqlite");
            let backend = sumimi::service::sqlite::SqliteBackend::open(&path).unwrap();
            (Arc::new(backend) as Arc<dyn Storage>, directory)
        }
        "postgres" => {
            let url = std::env::var("SUMIMI_TEST_PG").expect("SUMIMI_TEST_PG");
            let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
            backend.reset().unwrap();
            (Arc::new(backend) as Arc<dyn Storage>, directory)
        }
        "clickhouse" => {
            let url = std::env::var("SUMIMI_TEST_CLICKHOUSE")
                .unwrap_or_else(|_| "http://127.0.0.1:8123".to_string());
            let backend =
                sumimi::service::clickhouse::ClickHouseBackend::connect(&url, "sumimi_bench", &directory, None, None)
                    .unwrap();
            backend.reset().unwrap();
            (Arc::new(backend) as Arc<dyn Storage>, directory)
        }
        other => panic!("unknown engine '{other}' (duckdb, sqlite, postgres, clickhouse)"),
    }
}

/// **The bytes on the disk** — the file for the file engines, the tables' own
/// size for the server engines.
fn bytes(name: &str, storage: &Arc<dyn Storage>, path: &PathBuf) -> u64 {
    match name {
        "postgres" => storage.stats().map(|s| s.size_bytes as u64).unwrap_or(0),
        "clickhouse" => storage.stats().map(|s| s.size_bytes as u64).unwrap_or(0),
        // **The whole directory** — the facts of a site live in a file of
        // their own, beside the main one ⇒ ⇒ the size that answers "how much
        // room does this take" is everything under the directory.
        _ => tree(path),
    }
}

/// **The bytes of a file or a directory, and of everything under it.**
fn tree(path: &PathBuf) -> u64 {
    if path.is_file() {
        return std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0;
    let mut stack = vec![path.clone()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                total += std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "duckdb".to_string());
    let count: i64 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000);

    let (storage, path) = open(&name);
    storage.create_website("Example", Some("example.com"), 0, None,sumimi::service::db::NO_ORG)?;

    // **The write** — the product's own write path, in batches.
    let rows = hits(count);
    let started = Instant::now();
    for batch in rows.chunks(1_000) {
        storage.write_batch(batch)?;
    }
    let write = started.elapsed();

    let query = ReportQuery::new(SITE, window());

    // **The reports** — the dashboard's own questions.
    let started = Instant::now();
    let summary = storage.summary(&query)?;
    let summary_time = started.elapsed();

    let started = Instant::now();
    let pages = storage.breakdown(&query, Dimension::Url)?;
    let breakdown = started.elapsed();

    let size = bytes(&name, &storage, &path);
    let rows = summary.pageviews + summary.visitors + summary.views;

    println!("engine          {name}");
    println!("rows written    {count}");
    println!("write           {:.3} s   ({:.0} rows/s)", write.as_secs_f64(), count as f64 / write.as_secs_f64());
    println!("summary         {:.3} s   ({} page views, {} visitors, {} sessions)", summary_time.as_secs_f64(), summary.pageviews, summary.visitors, summary.views);
    println!("breakdown       {:.3} s   ({} pages)", breakdown.as_secs_f64(), pages.len());
    println!("on the disk     {size} B   ({:.1} B/row)", size as f64 / rows.max(1) as f64);
    Ok(())
}
