//! **What the cold tier reads for a site** — the probe.
//!
//! It opens an instance and prints, for one site, the org the cold tier has
//! for it and the read expression it builds. A site whose shards are on disk
//! but whose expression is empty is a site the reports cannot see.
//!
//! ```bash
//! cargo run --release --example cold_read_probe -p sumimi-service -- <db file> <site id>
//! ```

use sumimi::service::pool::Db;
use sumimi::service::storage::{ReportQuery, Storage, TimeRange};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("the database file");
    let site = args.next().expect("the site id");

    let db = Db::open(std::path::Path::new(&path), "256MB")?;
    println!("the cold tier's org for the site: {:?}", db.cold().org_of(&site));
    println!(
        "the read expression: {:?}",
        db.cold().read_expr(&site, "website_event")
    );
    let dir = db.cold().site_dir(&site);
    println!("the cold directory: {}", dir.display());
    println!("it is there: {}", dir.is_dir());

    // **And what the report itself says.**
    let range = TimeRange {
        start: chrono::NaiveDate::from_ymd_opt(2023, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap(),
        end: chrono::NaiveDate::from_ymd_opt(2026, 12, 31)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap(),
    };
    let query = ReportQuery::new(&site, range);
    let summary = db.summary(&query)?;
    println!("the summary: {:?}", summary);
    Ok(())
}
