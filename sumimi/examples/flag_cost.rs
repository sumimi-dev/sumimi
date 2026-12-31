//! **The flag's cost** — the write, the disk and the read.
//!
//! **The same program runs on the version before the flag became a level and
//! on the version after it** ⇒ the difference is the change's cost: the flag
//! became an integer (the level the properties are at) and the mask column
//! appeared.
//!
//! **The path is the product's**: the rows are built by `db::event_row` and
//! written through the crate's writer, a batch at a time — the same thing the
//! server does. The reads are the reports' own (`summary` and the breakdown
//! by path).
//!
//! **The hits are the real traffic's shape**: 24% of them carry properties,
//! and those carry 2.8 properties each (four slots).
//!
//! ```bash
//! cargo run --release --example flag_cost -p sumimi-service
//! ```

use std::path::Path;
use std::time::Instant;

use sumimi::service::models::{Hit, HitKind, Property, PropertyValue};
use sumimi::service::pool::Db;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};

/// How many hits (`FLAG_EVENTS`).
fn events() -> usize {
    std::env::var("FLAG_EVENTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000)
}

/// The batch size the writer uses by default.
const BATCH: usize = 1_000;

/// The hits of one batch — the real traffic's shape.
fn hits(start: usize) -> Vec<Hit> {
    let base = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    (start..start + BATCH)
        .map(|g| {
            let mut hit = Hit {
                website_id: "site-1".to_string(),
                kind: HitKind::Event,
                created_at: base + chrono::Duration::seconds(g as i64),
                url: Some(format!("/p-{}", g % 50)),
                name: Some(format!("event-{}", g % 50)),
                region: Some(format!("c-{}", g % 30)),
                lcp: Some(((g % 10000) as f64) / 100.0),
                ..Hit::default()
            };
            if g % 100 < 24 {
                hit.properties = vec![
                    Property {
                        key: "price".to_string(),
                        value: PropertyValue::Number(((g % 1000) as f64) / 10.0),
                    },
                    Property {
                        key: "sku".to_string(),
                        value: PropertyValue::Text(format!("sku-{}", g % 50)),
                    },
                    Property {
                        key: "qty".to_string(),
                        value: PropertyValue::Number((g % 7) as f64),
                    },
                ];
            }
            hit
        })
        .collect()
}

/// The size of a file, in bytes.
fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Every file of the instance — the main one and the site's.
fn instance_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// The middle of a list of times.
fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[times.len() / 2]
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("sumimi-flag-cost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("sumimi.duckdb");

    let db = Db::open(&path, "256MB")?;
    let _website = db
        .create_website("Example", Some("example.com"), 0, None,sumimi::service::db::NO_ORG)?
        .id;

    // **The write** — a batch at a time, the way the server writes.
    let total = events();
    let started = Instant::now();
    for start in (0..total).step_by(BATCH) {
        db.write_batch(&hits(start))?;
    }
    let write = started.elapsed().as_secs_f64();

    // **The disk** — after a checkpoint, so the numbers are the data and not
    // the log beside it. **The site's own file is checkpointed by its name**:
    // the main connection's checkpoint does not reach the attached files.
    let alias = db.ensure_site("site-1")?;
    db.with_write(|conn| {
        conn.execute_batch(&format!("FORCE CHECKPOINT; CHECKPOINT {alias};"))
            .map_err(|err| anyhow::anyhow!("{err}"))
    })?;
    let main = size_of(&path);
    let site_bytes: u64 = instance_files(&dir)
        .iter()
        .filter(|file| file.to_string_lossy().contains("s_site_1"))
        .map(|file| size_of(file))
        .sum();

    // **The reads** — the summary and the breakdown by path, three rounds
    // each, the median.
    // **The query is about the site the rows belong to** — the hits carry the
    // name of the site they are for.
    let query = ReportQuery::new(
        "site-1",
        TimeRange {
            start: chrono::NaiveDate::from_ymd_opt(2026, 11, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
            end: chrono::NaiveDate::from_ymd_opt(2026, 12, 31)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
        },
    );
    let mut summary_times = Vec::new();
    let mut pages_times = Vec::new();
    for _ in 0..3 {
        let started = Instant::now();
        let _ = db.summary(&query)?;
        summary_times.push(started.elapsed().as_secs_f64() * 1000.0);

        let started = Instant::now();
        let _ = db.breakdown(&query, Dimension::Url)?;
        pages_times.push(started.elapsed().as_secs_f64() * 1000.0);
    }

    println!("hits            {total}");
    println!(
        "write           {write:.2} s   ({:.2} us/row)",
        write * 1_000_000.0 / total as f64
    );
    println!("disk main       {main} B");
    println!(
        "disk site       {site_bytes} B   ({:.1} B/row)",
        site_bytes as f64 / total as f64
    );
    println!("read summary    {:.2} ms", median(summary_times));
    println!("read pages      {:.2} ms", median(pages_times));

    // **Every file of the instance** — the main one and the site's.
    println!("--- the files ---");
    for file in instance_files(&dir) {
        println!("  {:>10} B  {}", size_of(&file), file.display());
    }

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
