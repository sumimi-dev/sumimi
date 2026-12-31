//! **A corpus lands in the instance, and the reports read it.**
//!
//! The corpus is a directory of Parquet files, one per site — the shape the
//! importer takes. The import writes the rows into the cold tier, as the
//! standard Iceberg tables, and the reports read them from there.
//!
//! **The write runs in a process of its own**: DuckDB's iceberg writer trips
//! a debug assertion when the connection is dropped ⇒ ⇒ the process that
//! writes leaves before the connection does. (The release build — the one
//! that ships — is not affected.)

use std::path::{Path, PathBuf};
use std::process::Command;

use sumimi::service::db::Orgs;
use sumimi::service::pool::Db;
use sumimi::service::storage::{ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// The site the corpus carries.
const SITE: &str = "acme-site";

/// A temporary directory of its own.
fn work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "sumimi-import-{name}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **The child's turn** — the import, and nothing else.
///
/// The child is this same test, with the corpus and the instance named in the
/// environment ⇒ ⇒ so the write happens in a process that leaves before the
/// connection does.
fn child() -> ! {
    let corpus = PathBuf::from(std::env::var("SUMIMI_IMPORT_CORPUS").unwrap());
    let instance = PathBuf::from(std::env::var("SUMIMI_IMPORT_INSTANCE").unwrap());

    let org = "acme-org";
    let orgs = Orgs {
        default: org.to_string(),
        sites: std::fs::read_dir(&corpus)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().to_string(),
                    org.to_string(),
                )
            })
            .collect(),
        ..Default::default()
    };
    let db = Db::open_with(
        &instance.join("data.duckdb"),
        "256MB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .unwrap();

    match sumimi::service::import::corpus(&db, org, &corpus) {
        Ok(_) => std::process::exit(0),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

/// **The site's table, with the catalog it is in** — the fact table of a
/// site lives in a file of its own, and the file is a catalog ⇒ ⇒ the
/// statement says which one.
fn site_table(db: &Db) -> String {
    db.with_read(|conn| {
        let catalog: String = conn
            .query_row(
                "SELECT table_catalog FROM information_schema.tables \
                 WHERE table_name = 'website_event' LIMIT 1",
                [],
                |row| row.get(0),
            )
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        Ok(format!("\"{catalog}\".website_event"))
    })
    .unwrap()
}

/// **The rows of the source, written out as the corpus's file.**
fn write_corpus_file(source: &Db, root: &Path, directory: &str, website: &str) {
    let site = root.join(directory);
    std::fs::create_dir_all(&site).unwrap();
    let file = site.join("website_event.parquet");
    let path = file.to_string_lossy().replace('\'', "''");
    let table = site_table(source);
    source
        .with_write(|conn| {
            Ok(conn.execute_batch(&format!(
                "COPY (SELECT * FROM {table} WHERE website_id = '{website}') \
                 TO '{path}' (FORMAT PARQUET)"
            ))?)
        })
        .unwrap();
}

/// **The manifest** — the names of the sites.
fn write_manifest(root: &Path, site: &str) {
    std::fs::write(
        root.join("manifest.json"),
        format!(
            r#"{{"websites": [{{"website_id": "{site}", "name": "Acme", "domain": "acme.example"}}]}}"#
        ),
    )
    .unwrap();
}

/// The window the rows are in.
fn window() -> TimeRange {
    let now = chrono::Utc::now().naive_utc();
    TimeRange {
        start: now - chrono::Duration::days(7),
        end: now + chrono::Duration::days(1),
    }
}

/// **The rows of a corpus land in the instance, and the reports read them.**
#[test]
fn the_rows_of_a_corpus_land_in_the_instance() {
    // **The child's turn** — when the environment names the corpus.
    if std::env::var("SUMIMI_IMPORT_CORPUS").is_ok() {
        child();
    }

    let dir = work("corpus");
    let corpus = dir.join("corpus");
    let instance = dir.join("instance");

    // **The source** — a database with a few rows, and the corpus that
    // carries a copy of them.
    let source = Db::open(&dir.join("source.duckdb"), "256MB").unwrap();
    let website = source
        .create_website("Acme", Some("acme.example"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let now = chrono::Utc::now().naive_utc();
    source
        .write_batch(&[
            HitBuilder::new(&website, "v1", "p1")
                .at(now)
                .url("/one")
                .build(),
            HitBuilder::new(&website, "v1", "p1")
                .at(now)
                .url("/two")
                .build(),
        ])
        .unwrap();
    write_corpus_file(&source, &corpus, &website, &website);
    write_manifest(&corpus, &website);

    // **The import** — in a process of its own.
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_rows_of_a_corpus_land_in_the_instance",
            "--nocapture",
        ])
        .env("SUMIMI_IMPORT_CORPUS", &corpus)
        .env("SUMIMI_IMPORT_INSTANCE", &instance)
        .status()
        .unwrap();
    assert!(status.success(), "the import failed");

    // **The reports read them** — the rows went to the cold tier, and that
    // is where the reports look.
    let orgs = Orgs {
        default: "acme-org".to_string(),
        sites: [(website.clone(), "acme-org".to_string())]
            .into_iter()
            .collect(),
        ..Default::default()
    };
    let db = Db::open_with(
        &instance.join("data.duckdb"),
        "256MB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .unwrap();
    let summary = db.summary(&ReportQuery::new(&website, window())).unwrap();
    assert_eq!(summary.pageviews, 2, "the reports read the imported rows");
    assert_eq!(summary.visitors, 1, "the one visitor came with the rows");

    // **The site is registered** — under its own id, in the org.
    assert_eq!(
        db.org_of(&website),
        "acme-org",
        "the site belongs to the instance's own org"
    );
}

/// **A file in the wrong place is caught at the import, not in a report.**
#[test]
fn a_file_that_disagrees_with_its_directory_is_refused() {
    // **The child's turn** — when the environment names the corpus.
    if std::env::var("SUMIMI_IMPORT_CORPUS").is_ok() {
        child();
    }

    let dir = work("wrong");
    let corpus = dir.join("corpus");
    let instance = dir.join("instance");

    // **The source** — a database with one row, under another site's name.
    let source = Db::open(&dir.join("source.duckdb"), "256MB").unwrap();
    let website = source
        .create_website("Acme", Some("acme.example"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let now = chrono::Utc::now().naive_utc();
    source
        .write_batch(&[
            HitBuilder::new(&website, "v1", "p1")
                .at(now)
                .url("/one")
                .build(),
        ])
        .unwrap();

    // **The corpus** — the file carries the rows of another site.
    write_corpus_file(&source, &corpus, SITE, &website);
    write_manifest(&corpus, SITE);

    // **The import** — it has to refuse.
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_file_that_disagrees_with_its_directory_is_refused",
            "--nocapture",
        ])
        .env("SUMIMI_IMPORT_CORPUS", &corpus)
        .env("SUMIMI_IMPORT_INSTANCE", &instance)
        .output()
        .unwrap();
    assert!(!output.status.success(), "the import took the file");
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("disagree"),
        "the import says the directory and the file disagree: {message}"
    );
}
