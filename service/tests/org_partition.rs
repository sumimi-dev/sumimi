//! The org partition: **an org's data is one directory.**
//!
//! This is the promise the layout makes (schema v19), and it is checked the
//! only way that counts — against the files on the disk:
//!
//! * a site lives in **its org's folder** — not beside the main file;
//! * a site that moves to another org **moves its file** — the history goes
//!   with it;
//! * deleting an org **deletes its data** — the folder and the rows;
//! * an instance in the **old shape** is moved into the orgs' folders when it
//!   is opened — the rows are carried over, not lost.
//!
//! The path holds nothing but ids: the org's id and the site's own.

use std::path::{Path, PathBuf};

use sumimi_service::db;
use sumimi_service::models::Hit;
use sumimi_service::pool::Db;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-org-{name}-{}", std::process::id()));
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

/// **A site's file is in its org's folder** — and nowhere else.
#[test]
fn a_site_lives_in_its_orgs_folder() {
    let dir = temp_dir("in-folder");
    let path = dir.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();

    let org = "11111111-1111-1111-1111-111111111111";
    let website = db
        .create_website("One", Some("one.example"), 0, None, org)
        .unwrap();
    let hits: Vec<Hit> = (0..5)
        .map(|index| HitBuilder::new(&website.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();

    // **The file is in the org's folder** — the path holds the org's id and
    // the site's own id, and nothing else.
    let file = db::site_path(&path, org, &website.id, "duckdb");
    assert!(file.exists(), "the site's file: {}", file.display());
    assert_eq!(
        file.parent().unwrap(),
        db::org_dir(&path, org).join("data").join("sites").as_path(),
        "the site's file lives in its org's folder"
    );
    // **And the file is named after the site's own id** — no alias, no second
    // name on the disk.
    assert_eq!(
        file.file_name().unwrap().to_string_lossy(),
        format!("{}.duckdb", website.id),
        "the file is named after the site"
    );
    // **And it is not beside the main file any more.**
    assert!(
        !db::sites_dir(&path).join(format!("{}.duckdb", db::site_alias(&website.id))).exists(),
        "the old shape's directory does not hold it"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **Moving a site to another org moves its file** — the history goes with it.
#[test]
fn a_site_that_moves_takes_its_file_along() {
    let dir = temp_dir("move");
    let path = dir.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();

    let one = "11111111-1111-1111-1111-111111111111";
    let two = "22222222-2222-2222-2222-222222222222";
    let website = db
        .create_website("One", Some("one.example"), 0, None, one)
        .unwrap();
    let hits: Vec<Hit> = (0..5)
        .map(|index| HitBuilder::new(&website.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    assert_eq!(views(&db, &website.id), 5, "the site has its views");

    // **The move.**
    assert!(db.set_website_org(&website.id, two).unwrap());

    // **The file is in the new org's folder.**
    assert!(
        db::site_path(&path, two, &website.id, "duckdb").exists(),
        "the file is in the new org's folder"
    );
    assert!(
        !db::site_path(&path, one, &website.id, "duckdb").exists(),
        "the file is not in the old org's folder any more"
    );
    // **And the rows are the same rows** — the history did not go anywhere.
    assert_eq!(views(&db, &website.id), 5, "the site's history came along");

    let _ = std::fs::remove_dir_all(&dir);
}

/// **Deleting an org deletes its data** — the folder and the rows.
///
/// This is the sovereignty promise: the org's data is one directory, and
/// removing the org removes the data.
#[test]
fn deleting_an_org_deletes_its_data() {
    let dir = temp_dir("delete");
    let path = dir.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();

    let one = "11111111-1111-1111-1111-111111111111";
    let two = "22222222-2222-2222-2222-222222222222";
    let mine = db.create_website("Mine", Some("mine.example"), 0, None, one).unwrap();
    let theirs = db
        .create_website("Theirs", Some("theirs.example"), 0, None, two)
        .unwrap();
    let hits: Vec<Hit> = (0..5)
        .map(|index| HitBuilder::new(&mine.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();

    // **The org's folder is there.**
    assert!(db::org_dir(&path, one).is_dir(), "the org has a folder");

    // **The org goes ⇒ its data goes.**
    db.delete_org_data(one).unwrap();

    assert!(!db::org_dir(&path, one).exists(), "the org's folder is gone");
    assert!(db.website(&mine.id).unwrap().is_none(), "the site is gone");
    assert_eq!(views(&db, &mine.id), 0, "the site's rows are gone");
    // **And the other org's data is untouched.**
    assert!(db::org_dir(&path, two).is_dir(), "the other org still has its folder");
    assert!(
        db.website(&theirs.id).unwrap().is_some(),
        "the other org's site is still there"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **An instance in the old shape is moved into the orgs' folders.**
///
/// The rows are carried over — the site's file moves, and the rows stay in it.
#[test]
fn an_old_instance_is_moved_into_the_orgs_folders() {
    let dir = temp_dir("migrate");
    let path = dir.join("data.duckdb");
    let org = "11111111-1111-1111-1111-111111111111";
    let site = "site-1";

    // **The old shape**: the main file holds the site, and the site's file
    // lives beside it.
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE website (id VARCHAR PRIMARY KEY, name VARCHAR NOT NULL,
                domain VARCHAR, created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL,
                retention_days INTEGER NOT NULL DEFAULT 0, region_header VARCHAR,
                settings VARCHAR);
             CREATE TABLE meta (key VARCHAR PRIMARY KEY, value VARCHAR);
             INSERT INTO website VALUES ('site-1', 'Example', 'example.com',
                TIMESTAMP '2026-12-01 00:00:00', TIMESTAMP '2026-12-01 00:00:00', 0, NULL, NULL);
             INSERT INTO meta VALUES ('schema_version', '18');",
        )
        .unwrap();
    }
    {
        let file = db::sites_dir(&path).join(format!("{}.duckdb", db::site_alias(site)));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let conn = duckdb::Connection::open(&file).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE website_event ({});
             INSERT INTO website_event (event_id, website_id, visit_id, session_id, created_at)
             VALUES ('11111111-1111-1111-1111-111111111111', 'site-1',
                '22222222-2222-2222-2222-222222222222',
                '\\x0102030405060708'::BLOB,
                TIMESTAMP '2026-12-01 00:00:00');",
            sumimi_service::db::event_columns_ddl(),
        ))
        .unwrap();
    }

    // **Opening it moves the file** — the org says where it belongs.
    let orgs = db::Orgs {
        default: org.to_string(),
        sites: one_site(org.to_string(), site.to_string()),
    };
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &orgs).unwrap();

    let moved = db::site_path(&path, org, site, "duckdb");
    assert!(moved.exists(), "the file moved into the org's folder: {}", moved.display());
    assert!(
        !db::sites_dir(&path)
            .join(format!("{}.duckdb", db::site_alias(site)))
            .exists(),
        "the old shape's directory does not hold it any more"
    );
    // **And the rows came along.**
    assert_eq!(views(&db, site), 1, "the site's rows are still there");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A one-entry map — the site's org.
fn one_site(org: String, site: String) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    map.insert(site, org);
    map
}

/// **The instance's files are the orgs' folders** — the walk finds them all.
#[test]
fn the_instance_files_include_the_orgs_sites() {
    let dir = temp_dir("files");
    let path = dir.join("data.duckdb");
    let db = Db::open(&path, "256MB").unwrap();

    let one = "11111111-1111-1111-1111-111111111111";
    let two = "22222222-2222-2222-2222-222222222222";
    let a = db.create_website("A", Some("a.example"), 0, None, one).unwrap();
    let b = db.create_website("B", Some("b.example"), 0, None, two).unwrap();

    let files = db::instance_files(&path, "duckdb");
    assert!(files.contains(&path), "the main file is part of the instance");
    assert!(
        files.contains(&db::site_path(&path, one, &a.id, "duckdb")),
        "the first org's site is part of the instance"
    );
    assert!(
        files.contains(&db::site_path(&path, two, &b.id, "duckdb")),
        "the second org's site is part of the instance"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **The path holds nothing but ids.**
#[test]
fn the_path_holds_nothing_but_ids() {
    let org = "11111111-1111-1111-1111-111111111111";
    let site = "22222222-2222-2222-2222-222222222222";
    let file = db::site_path(Path::new("/instance/data.duckdb"), org, site, "duckdb");
    assert_eq!(
        file.to_string_lossy(),
        format!("/instance/orgs/{org}/data/sites/{site}.duckdb")
    );
}
