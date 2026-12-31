//! **The write, one time, and what is on the disk afterwards.**
use std::time::Instant;

use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::testing::dataset;

fn main() -> anyhow::Result<()> {
    let site_ids: Vec<String> = (1..=3).map(|index| format!("site-{index}")).collect();
    let dataset = dataset::build(dataset::visitors_per_day_for(1_000_000), &site_ids);
    let hits = dataset.hits.clone();
    let path = std::env::temp_dir().join("sumimi-write-diag.duckdb");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(sumimi::service::db::sites_dir(&path));

    let db = Db::open_with(&path, "256MB", "256MB", "1GB", 0, &sumimi::service::db::Orgs::default())?;
    let website = db.create_website("The Blog", Some("blog.example.com"), 0, None, sumimi::service::db::NO_ORG)?;
    let mut remapped = hits.clone();
    for hit in remapped.iter_mut() {
        hit.website_id = website.id.clone();
    }
    let started = Instant::now();
    for chunk in remapped[..remapped.len() / 2].chunks(5_000) {
        db.write_batch(chunk)?;
    }
    for chunk in remapped[remapped.len() / 2..].chunks(100) {
        db.write_batch(chunk)?;
    }
    println!("the write: {:.2} s", started.elapsed().as_secs_f64());

    // **Before the checkpoint**
    db.with_connection(|conn| {
        let (total, used): (i64, i64) = conn.query_row(
            "SELECT total_blocks * block_size, used_blocks * block_size \
             FROM pragma_database_size()",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let wal: String = conn.query_row(
            "SELECT wal_size FROM pragma_database_size()",
            [],
            |row| row.get(0),
        )?;
        println!("before the checkpoint: the file {total} B · the used {used} B · the WAL {wal} B");
        Ok(())
    })?;

    db.with_connection(|conn| {
        conn.execute_batch("CHECKPOINT;")?;
        Ok(())
    })?;

    // **After the checkpoint**
    db.with_connection(|conn| {
        let (total, used): (i64, i64) = conn.query_row(
            "SELECT total_blocks * block_size, used_blocks * block_size \
             FROM pragma_database_size()",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let wal: String = conn.query_row(
            "SELECT wal_size FROM pragma_database_size()",
            [],
            |row| row.get(0),
        )?;
        println!("after the checkpoint:  the file {total} B · the used {used} B · the WAL {wal} B");
        // **The compression per column** — the first few.
        let mut stmt = conn.prepare(
            "SELECT column_name, compression FROM pragma_storage_info('website_event') \
             WHERE compression != 'Uncompressed' LIMIT 8",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let kind: String = row.get(1)?;
            println!("  {name:24} {kind}");
        }
        Ok(())
    })?;
    Ok(())
}
