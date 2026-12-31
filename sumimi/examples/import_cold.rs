//! **Import a Parquet of our shape into an instance's cold tier.**
//!
//! **The rows land in standard Iceberg tables** — one per site — beside the
//! DuckDB file ⇒ ⇒ the reports read them (the cold tier is read as one table
//! with the hot rows) and any Iceberg reader reads them too (`iceberg_scan`,
//! Spark, Snowflake).
//!
//! **Nothing is loaded into the DuckDB file** — the product's path from a
//! Parquet to a running instance does not convert the file into DuckDB rows;
//! the rows go to the cold tier, where the rows that age out go anyway.
//!
//! Then the instance is asked the questions a dashboard asks, so the numbers
//! can be read off it.
//!
//! ```bash
//! cargo run --release --example import_cold -p sumimi-service -- \
//!     --instance /tmp/imported \
//!     --file /tmp/umami-parquet/website_event-rewrite.parquet
//! ```
//!
//! **The website comes with the rows**: the file's `website_id` is the site
//! the rows belong to, and the instance registers it under that id — so the
//! rows are where they say they are.

use std::path::{Path, PathBuf};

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

/// The bytes of a file.
fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// The bytes of a directory, and of everything under it.
fn size_of_tree(path: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                total += size_of(&path);
            }
        }
    }
    total
}

fn main() -> anyhow::Result<()> {
    let instance = instance();
    let file = file();
    let escaped = file.to_string_lossy().replace('\'', "''");

    let _ = std::fs::remove_dir_all(&instance);
    std::fs::create_dir_all(&instance)?;
    let db = Db::open(&instance.join("sumimi.duckdb"), "4GB")?;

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

    // **The rows go into the cold tier** — one Iceberg table per site.
    println!("--- the Iceberg tables ---");
    let mut written = 0;
    for (id, _) in &sites {
        let source = format!(
            "SELECT * FROM read_parquet('{escaped}') WHERE website_id = '{id}'"
        );
        let rows = db.with_write(|conn| {
            sumimi::service::cold::write_iceberg(
                conn,
                db.cold(),
                id,
                "website_event",
                &source,
            )
        })?;
        written += rows;
        let bytes = size_of_tree(&db.cold().iceberg_table_dir(id, "website_event"));
        println!("  {id}   {rows} rows   {bytes} B");
    }

    // **The window the rows are in.**
    let (start, end): (chrono::NaiveDateTime, chrono::NaiveDateTime) = db.with_read(|conn| {
        conn.query_row(
            &format!("SELECT min(created_at), max(created_at) FROM read_parquet('{escaped}')"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| anyhow::anyhow!("{err}"))
    })?;

    // **The biggest site** — the one the numbers below are about.
    let website_id = sites
        .first()
        .map(|(id, _)| id.clone())
        .ok_or_else(|| anyhow::anyhow!("the file has no rows"))?;

    let query = ReportQuery::new(
        &website_id,
        TimeRange {
            start: start - chrono::Duration::days(1),
            end: end + chrono::Duration::days(1),
        },
    );

    let summary = db.summary(&query)?;
    println!("file            {}", file.display());
    println!("rows            {written}");
    println!("window          {start} .. {end}");

    // **The numbers a dashboard asks for** — they come from the cold tier.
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
    let cold = size_of_tree(db.cold().root());
    let hot = size_of(&instance.join("sumimi.duckdb"));
    println!("--- the disk ---");
    println!("source file     {} B", size_of(&file));
    println!("cold tier       {cold} B   ({:.1} B/row)", cold as f64 / written.max(1) as f64);
    println!("hot file        {hot} B");

    Ok(())
}
