//! The Iceberg tables of the cold tier: the rows that come from an import
//! land in a standard Iceberg table, and the reports read them as they read
//! the shards.
//!
//! **The rows move; the answers do not** — the same promise the shards make.

use std::path::{Path, PathBuf};

use sumimi::service::pool::Db;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// A temporary directory that cleans itself up.
struct Temp(PathBuf);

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

/// Ten page views of one site.
fn hits(website_id: &str) -> Vec<sumimi::service::models::Hit> {
    let now = chrono::Utc::now().naive_utc();
    (0..10)
        .map(|index| {
            HitBuilder::new(
                website_id,
                &format!("session-{index}"),
                &format!("visitor-{}", index % 4),
            )
            .url(if index % 2 == 0 { "/a" } else { "/b" })
            .region("DE")
            .at(now - chrono::Duration::days(3 + index % 3))
            .build()
        })
        .collect()
}

/// **The imported rows are read by the reports.**
///
/// **The write runs in a process of its own**: DuckDB's iceberg writer trips
/// a debug assertion when the connection is dropped ⇒ ⇒ the process that
/// writes leaves before the connection does. (The release build — the one
/// that ships — is not affected.)
#[test]
fn the_imported_rows_are_read_by_the_reports() {
    // **The child's turn** — the write, and nothing else.
    if let Ok(path) = std::env::var("SUMIMI_ICEBERG_PATH") {
        child(Path::new(&path));
    }

    let directory = Temp::new("iceberg");
    let path = directory.0.join("data.duckdb");

    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_imported_rows_are_read_by_the_reports",
            "--nocapture",
        ])
        .env("SUMIMI_ICEBERG_PATH", &path)
        .status()
        .unwrap();
    assert!(status.success(), "the write failed");

    // **The site the rows belong to** — the writer leaves it behind.
    let site = std::fs::read_to_string(directory.0.join("site.txt"))
        .unwrap()
        .trim()
        .to_string();

    // **The table is in the standard layout** — the data files and the
    // Iceberg metadata.
    let db = Db::open(&path, "128MB").unwrap();
    let table = db.cold().iceberg_table_dir(&site, "website_event");
    assert!(table.join("data").is_dir(), "the data files are there");
    assert!(table.join("metadata").is_dir(), "the metadata is there");

    // **The numbers are the same** — the rows are in the table now, and the
    // reports read them there.
    let query = ReportQuery::new(&site, TimeRange::last_days(7));
    let summary = db.summary(&query).unwrap();
    assert_eq!(summary.pageviews, 10, "the ten hits should be there");
    assert_eq!(summary.visitors, 4, "the four visitors should be there");

    let pages = db.breakdown(&query, Dimension::Url).unwrap();
    assert_eq!(pages.len(), 2, "the two pages should be there");
    for page in pages.iter() {
        assert_eq!(page.value, 5, "five hits on each page");
    }
}

/// **The child's half**: the rows go into the cold tier, and the hot rows go
/// away — the same move a migration makes.
fn child(path: &Path) -> ! {
    let db = Db::open(path, "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&hits(&site.id)).unwrap();
    let alias = sumimi::service::db::site_alias(&site.id);

    // **The rows go into the cold tier** — as a standard Iceberg table.
    let rows = db
        .with_write(|conn| {
            sumimi::service::cold::write_iceberg(
                conn,
                db.cold(),
                &site.id,
                "website_event",
                &format!("SELECT * FROM {alias}.website_event"),
            )
        })
        .unwrap();
    assert_eq!(rows, 10, "the table holds the ten hits");

    // **The hot rows go** — the rows moved to the cold tier.
    db.with_write(|conn| {
        conn.execute_batch(&format!("DELETE FROM {alias}.website_event"))
            .map_err(|err| anyhow::anyhow!("{err}"))
    })
    .unwrap();

    // **The site id** — the reader needs it.
    std::fs::write(path.with_file_name("site.txt"), &site.id).unwrap();

    // **Leave before the connection does** — see the test's note.
    std::process::exit(0);
}
