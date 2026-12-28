//! **The instance's own site — its data is merged into the layout by itself.**
//!
//! The product makes the self site (the panel watches itself), so the product
//! knows its name and its id. A layout change moves the files of the sites the
//! registry knows — and a site the registry has lost is **left behind**: its
//! file stays in the old tree, the site is not registered, and so its data is
//! in no report and in no backup.
//!
//! That is what this is about: the special site's data is merged in, the old
//! copy is gone, and there is **one copy of everything**.

use std::path::{Path, PathBuf};

use sumimi_service::db;
use sumimi_service::models::Hit;
use sumimi_service::pool::Db;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-self-{name}-{}", std::process::id()));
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

/// The org map, with the instance's own site named.
fn orgs(self_site: Option<String>) -> db::Orgs {
    db::Orgs {
        default: ORG.to_string(),
        sites: std::collections::HashMap::new(),
        targets: std::collections::HashMap::new(),
        self_site,
    }
}

/// **Copy a file — and its log.**
///
/// A DuckDB file's rows can be in the log beside it, so a file without its
/// log is not the file.
fn copy_file(from: &Path, to: &Path) {
    std::fs::copy(from, to).unwrap();
    // **The log** — the rows can be in it.
    let mut name = from.file_name().unwrap().to_os_string();
    name.push(".wal");
    let side = from.with_file_name(name);
    if side.exists() {
        let mut name = to.file_name().unwrap().to_os_string();
        name.push(".wal");
        std::fs::copy(&side, to.with_file_name(name)).unwrap();
    }
}

/// **Put the instance in the old shape.**
///
/// The site's file is in the flat tree beside the main file, and the site is
/// not registered any more — the state a layout change leaves behind.
///
/// **The file is copied aside first**: deleting the site erases the rows of
/// the file that is open, so the copy is what keeps the data.
fn old_shape(path: &Path, db: &Db, site_id: &str) -> PathBuf {
    let file = db::site_path(path, ORG, site_id, "duckdb");
    let aside = path
        .parent()
        .unwrap()
        .join(format!("{}.aside", db::site_alias(site_id)));
    copy_file(&file, &aside);
    db.delete_website(site_id).unwrap();

    // **And the copy goes to the flat tree** — where a site that the
    // registry has lost is left behind.
    let old = db::sites_dir(path).join(format!("{}.duckdb", db::site_alias(site_id)));
    std::fs::create_dir_all(db::sites_dir(path)).unwrap();
    copy_file(&aside, &old);
    let _ = std::fs::remove_file(&aside);
    old
}

/// **The special site's data is merged into the layout.**
///
/// The instance is in the old shape — the site's file is in the flat tree
/// beside the main file, and the site is not registered. The product opens it,
/// and the data is merged in: the file moves into the org's folder, the site
/// is registered, and the old copy is gone.
#[test]
fn the_special_sites_data_is_merged_in() {
    let dir = temp_dir("merge");
    let path = dir.join("data.duckdb");

    // **An instance with a site that has data.**
    let db = Db::open(&path, "256MB").unwrap();
    let site = db
        .create_website(db::SELF_SITE_NAME, None, 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..7)
        .map(|index| HitBuilder::new(&site.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    assert_eq!(views(&db, &site.id), 7, "the site has its views");

    // **The instance in the old shape.**
    let old_file = old_shape(&path, &db, &site.id);
    drop(db);

    // **The product opens it** — and the control plane says which site is the
    // instance's own.
    let mut map = orgs(Some(site.id.clone()));
    map.sites.insert(site.id.clone(), ORG.to_string());
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();

    // **The site is registered.**
    let website = db.website(&site.id).unwrap();
    assert!(
        website.is_some(),
        "the special site is registered after the merge"
    );
    assert_eq!(
        website.unwrap().name,
        db::SELF_SITE_NAME,
        "and it keeps the name the product gives it"
    );

    // **Its data is there.**
    assert_eq!(views(&db, &site.id), 7, "the site's rows came along");

    // **Its file is in the org's folder** — and the old copy is gone.
    let new_file = db::site_path(&path, ORG, &site.id, "duckdb");
    assert!(
        new_file.exists(),
        "the file is in the layout: {}",
        new_file.display()
    );
    assert!(
        !old_file.exists(),
        "the old copy is gone: {}",
        old_file.display()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **The merge happens once** — the second open does not do it again.
#[test]
fn the_merge_happens_once() {
    let dir = temp_dir("once");
    let path = dir.join("data.duckdb");

    let db = Db::open(&path, "256MB").unwrap();
    let site = db
        .create_website(db::SELF_SITE_NAME, None, 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..3)
        .map(|index| HitBuilder::new(&site.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    let old_file = old_shape(&path, &db, &site.id);
    drop(db);

    let mut map = orgs(Some(site.id.clone()));
    map.sites.insert(site.id.clone(), ORG.to_string());

    // **The first open merges.**
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();
    assert_eq!(views(&db, &site.id), 3, "the rows came along");
    drop(db);

    // **The second one finds everything in place** — one row, the same rows.
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();
    assert_eq!(views(&db, &site.id), 3, "the rows are still there");
    assert!(
        db.website(&site.id).unwrap().is_some(),
        "the site is registered once"
    );
    assert!(
        !old_file.exists(),
        "the old copy is still gone — the merge did not bring it back"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **A site that is registered already is left alone.**
#[test]
fn a_registered_site_is_left_alone() {
    let dir = temp_dir("registered");
    let path = dir.join("data.duckdb");

    let db = Db::open(&path, "256MB").unwrap();
    let site = db
        .create_website(db::SELF_SITE_NAME, None, 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..4)
        .map(|index| HitBuilder::new(&site.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    let file = db::site_path(&path, ORG, &site.id, "duckdb");
    drop(db);

    // **The site is registered and its file is in the layout** — so there is
    // nothing to merge, and the file does not move.
    let mut map = orgs(Some(site.id.clone()));
    map.sites.insert(site.id.clone(), ORG.to_string());
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();

    assert_eq!(views(&db, &site.id), 4, "the rows are still there");
    assert!(file.exists(), "the file is where it was");
    assert!(
        !db::sites_dir(&path)
            .join(format!("{}.duckdb", db::site_alias(&site.id)))
            .exists(),
        "and nothing came back to the old tree"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **The instance's own site exists** — even when the registry has lost it.
///
/// The product made it, so the product knows its name: the row is made with
/// that name, and the site is in the reports.
#[test]
fn the_special_site_is_made_when_it_is_missing() {
    let dir = temp_dir("made");
    let path = dir.join("data.duckdb");
    let id = "99999999-9999-9999-9999-999999999999";

    // **The control plane says which site is the instance's own** — and the
    // data plane does not have it.
    let mut map = orgs(Some(id.to_string()));
    map.sites.insert(id.to_string(), ORG.to_string());
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();

    let website = db.website(id).unwrap();
    assert!(
        website.is_some(),
        "the instance's own site is registered, even without a file"
    );
    assert_eq!(website.unwrap().name, db::SELF_SITE_NAME);

    let _ = std::fs::remove_dir_all(&dir);
}

/// **The other sites are not touched** by the merge.
#[test]
fn the_other_sites_are_not_touched() {
    let dir = temp_dir("others");
    let path = dir.join("data.duckdb");

    let db = Db::open(&path, "256MB").unwrap();
    let other = db
        .create_website("Other", Some("other.example"), 0, None, ORG)
        .unwrap();
    let hits: Vec<Hit> = (0..2)
        .map(|index| HitBuilder::new(&other.id, "s1", "v1").url(format!("/{index}")).build())
        .collect();
    db.write_batch(&hits).unwrap();
    drop(db);

    // **A special site that the instance never had.**
    let mut map = orgs(Some(
        "99999999-9999-9999-9999-999999999999".to_string(),
    ));
    map.sites.insert(other.id.clone(), ORG.to_string());
    let db = Db::open_with(&path, "256MB", "32MB", "2GB", 0, &map).unwrap();

    assert_eq!(views(&db, &other.id), 2, "the other site keeps its rows");
    assert!(
        db.website(&other.id).unwrap().is_some(),
        "the other site is still registered"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
