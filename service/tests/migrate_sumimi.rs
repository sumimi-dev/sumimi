//! **An older sumimi instance becomes this one's history.**
//!
//! The rows are the same product's rows, so they are carried over **as they
//! are** — every column, every id. This is the test of that:
//!
//! * the site comes with the same id ⇒ ⇒ so the collector's website id keeps
//!   working;
//! * its rows come with it ⇒ ⇒ — the hot ones and the cold ones;
//! * the numbers the reports give are **the same numbers** the old instance
//!   gave ⇒ ⇒;
//! * the old instance is **not touched** ⇒ ⇒ — it is somebody else's
//!   instance ⇒ ⇒.

use std::path::{Path, PathBuf};

use sumimi_service::db;
use sumimi_service::migrate;
use sumimi_service::models::Hit;
use sumimi_service::pool::Db;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

/// How many page views a site holds.
fn views(db: &Db, website: &str) -> i64 {
    let mut query = ReportQuery::new(website, all_time());
    query.limit = 1000;
    db.event_log(&query).map(|rows| rows.len() as i64).unwrap_or(0)
}

/// The org the sites live in.
const ORG: &str = "11111111-1111-1111-1111-111111111111";

/// **The old instance** — a directory with a data file in it.
fn old_instance(dir: &Path) -> PathBuf {
    let path = dir.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();
    let site = db
        .create_website("Sumimi", None, 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..9)
        .map(|index| HitBuilder::new(&site.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    assert_eq!(views(&db, &site.id), 9, "the old instance has its rows");
    drop(db);
    dir.to_path_buf()
}

/// **The rows come across — and the numbers are the same.**
#[test]
fn the_old_instances_rows_come_across() {
    let root = temp_dir("rows");
    let source = old_instance(&root.join("old"));
    let target_path = root.join("new").join("data.duckdb");
    std::fs::create_dir_all(root.join("new")).unwrap();

    // **The new instance.**
    let target = Db::open(&target_path, "256MB").unwrap();

    let report = migrate::sumimi(&target, &source, None).unwrap();

    // **The site came with the same id** — the collector's website id keeps
    // working.
    assert_eq!(report.sites.len(), 1, "one site came across");
    let site = &report.sites[0];
    assert_eq!(site.name, "Sumimi", "and it keeps its name");
    assert_eq!(site.events, 9, "and its rows");
    assert_eq!(report.events, 9, "all of them");

    // **The rows are in the new instance.**
    let id = &site.id;
    assert!(
        target.website(id).unwrap().is_some(),
        "the site is registered in the new instance"
    );
    assert_eq!(views(&target, id), 9, "and its rows are there");

    // **The numbers are the same numbers.**
    let old = Db::open(&source.join("data.duckdb"), "256MB").unwrap();
    let before = old.summary(&ReportQuery::new(id, all_time())).unwrap();
    let after = target.summary(&ReportQuery::new(id, all_time())).unwrap();
    assert_eq!(
        format!("{before:?}"),
        format!("{after:?}"),
        "the report gives the same numbers in both instances"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// **The old instance is not touched.**
#[test]
fn the_old_instance_is_not_touched() {
    let root = temp_dir("untouched");
    let source = old_instance(&root.join("old"));
    let target_path = root.join("new").join("data.duckdb");
    std::fs::create_dir_all(root.join("new")).unwrap();

    // **The files of the old instance, before and after.**
    let before = files_of(&source);
    let target = Db::open(&target_path, "256MB").unwrap();
    migrate::sumimi(&target, &source, None).unwrap();
    drop(target);
    let after = files_of(&source);

    assert_eq!(before, after, "the old instance's files are the same");

    let _ = std::fs::remove_dir_all(&root);
}

/// **The files of a directory, with their sizes and their moments.
fn files_of(dir: &Path) -> Vec<(PathBuf, u64, u64)> {
    let mut out: Vec<(PathBuf, u64, u64)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            let moment = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|time| time.as_secs())
                .unwrap_or(0);
            out.push((path, size, moment));
        }
    }
    out.sort();
    out
}

/// **A second run does not double the rows.**
#[test]
fn a_second_run_does_not_double_the_rows() {
    let root = temp_dir("twice");
    let source = old_instance(&root.join("old"));
    let target_path = root.join("new").join("data.duckdb");
    std::fs::create_dir_all(root.join("new")).unwrap();

    let target = Db::open(&target_path, "256MB").unwrap();
    migrate::sumimi(&target, &source, None).unwrap();
    let first = target
        .summary(&ReportQuery::new(&report_id(&target), all_time()))
        .unwrap();
    drop(target);

    // **The second run** — the site is registered already ⇒ ⇒ and its table
    // is written again ⇒ ⇒ — but the rows are the same rows ⇒ ⇒.
    let target = Db::open(&target_path, "256MB").unwrap();
    migrate::sumimi(&target, &source, None).unwrap();
    let second = target
        .summary(&ReportQuery::new(&report_id(&target), all_time()))
        .unwrap();

    assert_eq!(
        format!("{first:?}"),
        format!("{second:?}"),
        "the numbers are the same after the second run"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// **The one site of the instance** — its id.
fn report_id(db: &Db) -> String {
    db.with_read(db::site_ids)
        .unwrap()
        .into_iter()
        .next()
        .unwrap()
}

/// **The instance's own site comes across — even when the source's registry
/// has lost it.**
///
/// The layout change moved the files of the sites the registry knew, and the
/// registry's own row went with it. The control plane still says which site
/// the instance watches itself with, and the file is still there — so the
/// rows come across.
#[test]
fn the_own_site_comes_across_even_when_the_registry_lost_it() {
    let root = temp_dir("own");
    let source = root.join("old");
    let target_path = root.join("new").join("data.duckdb");
    std::fs::create_dir_all(root.join("new")).unwrap();

    // **An old instance with a site whose row the registry has lost.**
    let path = source.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();
    let site = db
        .create_website(db::SELF_SITE_NAME, None, 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..5)
        .map(|index| HitBuilder::new(&site.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    // **The file is copied aside** — deleting the site erases the rows of the
    // file that is open, so the copy is what keeps the data.
    let aside = path
        .parent()
        .unwrap()
        .join(format!("{}.aside", db::site_alias(&site.id)));
    copy_file(&db::site_path(&path, ORG, &site.id, "duckdb"), &aside);
    // **And the copy goes to the flat tree** — where the layout change left
    // it.
    let flat = db::sites_dir(&path).join(format!("{}.duckdb", db::site_alias(&site.id)));
    std::fs::create_dir_all(db::sites_dir(&path)).unwrap();
    copy_file(&aside, &flat);
    let _ = std::fs::remove_file(&aside);
    // **And the registry has lost the site.**
    db.delete_website(&site.id).unwrap();
    drop(db);

    // **The new instance** — the control plane says which site it is.
    let target = Db::open(&target_path, "256MB").unwrap();
    let report = migrate::sumimi(&target, &source, Some(&site.id)).unwrap();

    assert_eq!(report.sites.len(), 1, "the own site came across");
    assert_eq!(report.sites[0].id, site.id, "with the same id");
    assert_eq!(report.sites[0].name, db::SELF_SITE_NAME, "and the product's name");
    assert_eq!(report.events, 5, "and its rows");
    assert_eq!(views(&target, &site.id), 5, "and they are in the new instance");

    let _ = std::fs::remove_dir_all(&root);
}

/// **Copy a file — and its log.**
///
/// A DuckDB file's rows can be in the log beside it, so a file without its
/// log is not the file.
fn copy_file(from: &Path, to: &Path) {
    std::fs::copy(from, to).unwrap();
    let mut name = from.file_name().unwrap().to_os_string();
    name.push(".wal");
    let side = from.with_file_name(name);
    if side.exists() {
        let mut name = to.file_name().unwrap().to_os_string();
        name.push(".wal");
        std::fs::copy(&side, to.with_file_name(name)).unwrap();
    }
}
