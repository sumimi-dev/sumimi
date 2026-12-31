//! **Load a Parquet of our shape into an instance.**
//!
//! The file holds the rows in the shape of the event table — the same columns,
//! the same order, the same types — so they go in as they are: **the instance
//! is made by the product's own code** (the schema, the site's file, the
//! migrations), and the rows are added to it.
//!
//! Then the instance is asked the questions a dashboard asks, so the numbers
//! can be read off it.
//!
//! ```bash
//! cargo run --release --example import_parquet -p sumimi-service -- \
//!     --instance /tmp/imported --file /tmp/umami-parquet/website_event-shape.parquet
//! ```
//!
//! **The website comes with the rows**: the file's `website_id` is the site
//! the rows belong to, and the instance registers it under that id — so the
//! rows are where they say they are.

use std::path::PathBuf;

use sumimi::service::pool::Db;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};

/// The instance the rows go into.
fn instance() -> PathBuf {
    std::env::var("IMPORT_INSTANCE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/sumimi-import"))
}

/// The Parquet file.
fn file() -> PathBuf {
    std::env::var("IMPORT_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/umami-parquet/website_event-shape.parquet"))
}

fn main() -> anyhow::Result<()> {
    let instance = instance();
    let file = file();
    let escaped = file.to_string_lossy().replace('\'', "''");

    let _ = std::fs::remove_dir_all(&instance);
    std::fs::create_dir_all(&instance)?;
    let db = Db::open(&instance.join("sumimi.duckdb"), "256MB")?;

    // **The sites the rows belong to** — the file's own website ids.
    let sites: Vec<(String, i64)> = db.with_read(|conn| {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT website_id::VARCHAR, count(*) AS n \
                 FROM read_parquet('{escaped}') GROUP BY 1 ORDER BY n DESC"
            ))
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        let mut sites = Vec::new();
        for row in rows {
            sites.push(row.map_err(|err| anyhow::anyhow!("{err}"))?);
        }
        Ok(sites)
    })?;
    println!("--- the sites in the file ---");
    for (id, rows) in &sites {
        println!("  {id}   {rows} rows");
    }

    // **The sites are registered** under their own ids, and their files are
    // made (with the schema, and with the migrations that belong to them).
    for (id, _) in &sites {
        db.with_write(|conn| {
            conn.execute_batch(&format!(
                "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, \
                                      region_header, settings) \
                 SELECT '{id}', 'Imported', NULL, now(), now(), 0, NULL, NULL \
                 WHERE NOT EXISTS (SELECT 1 FROM website WHERE id = '{id}');"
            ))
            .map_err(|err| anyhow::anyhow!("{err}"))
        })?;
        db.ensure_site(id)?;
    }

    // **The biggest site** — the one the numbers below are about.
    let website_id = sites
        .first()
        .map(|(id, _)| id.clone())
        .ok_or_else(|| anyhow::anyhow!("the file has no rows"))?;
    let alias = db.ensure_site(&website_id)?;

    // **The rows go in** — the columns are the same, in the same order.
    let started = std::time::Instant::now();
    let loaded: i64 = db.with_write(|conn| {
        conn.query_row(
            &format!(
                "INSERT INTO {alias}.website_event \
                 SELECT * FROM read_parquet('{escaped}')"
            ),
            [],
            |row| row.get(0),
        )
        .map_err(|err| anyhow::anyhow!("{err}"))
    })?;
    let load = started.elapsed().as_secs_f64();

    // **The window the rows are in.**
    let (start, end): (chrono::NaiveDateTime, chrono::NaiveDateTime) = db.with_read(|conn| {
        conn.query_row(
            &format!("SELECT min(created_at), max(created_at) FROM {alias}.website_event"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| anyhow::anyhow!("{err}"))
    })?;

    let query = ReportQuery::new(
        &website_id,
        TimeRange {
            start: start - chrono::Duration::days(1),
            end: end + chrono::Duration::days(1),
        },
    );

    let summary = db.summary(&query)?;
    println!("file            {}", file.display());
    println!("rows            {loaded}   ({load:.2} s)");
    println!("window          {start} .. {end}");

    // **The numbers a dashboard asks for.**
    println!("--- the summary ---");
    println!("page views      {}", summary.pageviews);
    println!("visitors        {}", summary.visitors);
    println!("sessions        {}", summary.views);
    println!("bounces         {}", summary.bounces);
    println!("avg duration    {:.2} s", summary.visit_duration);

    for (name, dimension) in [
        ("the top pages", Dimension::Url),
        ("the regions", Dimension::Region),
        ("the subdivisions", Dimension::Subdivision),
        ("the cities", Dimension::City),
        ("the browsers", Dimension::Browser),
    ] {
        let rows = db.breakdown(&query, dimension)?;
        println!("--- {name} ({}) ---", rows.len());
        for row in rows.iter().take(5) {
            println!("  {:<28} {:>10}", row.name, row.value);
        }
    }

    // **The disk it took.**
    db.with_read(|conn| {
        conn.execute_batch("CHECKPOINT;")
            .map_err(|err| anyhow::anyhow!("{err}"))
    })?;
    let site = sumimi::service::db::site_path(&instance.join("sumimi.duckdb"),sumimi::service::db::NO_ORG, &website_id, "duckdb");
    let bytes = std::fs::metadata(&site).map(|m| m.len()).unwrap_or(0);
    println!("--- the disk ---");
    println!(
        "site file       {bytes} B   ({:.1} B/row)",
        bytes as f64 / loaded.max(1) as f64
    );

    Ok(())
}
