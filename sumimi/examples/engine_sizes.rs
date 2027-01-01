//! **How much room does the same rows take in each engine?**
//!
//! The rows are **real** — a corpus of a real site's traffic — and they go
//! into the four engines through the product's own writer, so every engine
//! holds the same rows in the same shape.
//!
//! Then each one is measured **the way it is stored**: the file on the disk
//! for the two that are files, the table's own size for the two that are
//! servers.
//!
//! ```bash
//! cargo run --release --example engine_sizes -p sumimi -- \
//!     --corpus ~/.x-repo/github.com/sumimi-dev/corpus/corpus/v1
//! ```
//!
//! **The PostgreSQL and the ClickHouse are optional** — without their
//! addresses the two columns are empty, and the two that are files are still
//! measured.

use std::path::{Path, PathBuf};

use sumimi::service::clickhouse::ClickHouseBackend;
use sumimi::service::models::Hit;
use sumimi::service::pool::Db;
use sumimi::service::postgres::PostgresBackend;
use sumimi::service::sqlite::SqliteBackend;
use sumimi::service::storage::Storage;
use sumimi::service::testing::deep::DeepRead;

/// The corpus — the directory that holds one Parquet per site.
fn corpus() -> PathBuf {
    std::env::var("CORPUS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(
                "/Users/l/.x-repo/github.com/sumimi-dev/corpus/corpus/v1",
            )
        })
}

/// The scratch directory.
fn scratch() -> PathBuf {
    std::env::var("SCRATCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/sumimi-engine-sizes"))
}

/// **The bytes of a file** — or of a directory, added up.
fn bytes_of(path: &Path) -> u64 {
    if path.is_file() {
        return std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                total += bytes_of(&entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    total
}

/// **The rows of the corpus** — read into the product's own shape.
///
/// ⇒ ⇒ **Through DuckDB** ⇒ ⇒ ⇒ — the corpus is Parquet and DuckDB reads
/// Parquet ⇒ ⇒ ⇒ ⇒ — and then the rows come back out of it as the product's
/// own `Hit` ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn read_the_corpus() -> anyhow::Result<Vec<Hit>> {
    let root = corpus();
    let mut out: Vec<Hit> = Vec::new();
    let mut sites: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&root)? {
        let path = entry?.path();
        let file = path.join("website_event.parquet");
        if !file.is_file() {
            continue;
        }
        let id = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        sites.push(id);
    }
    // **The sites, biggest first** ⇒ ⇒ ⇒ — and only as many as the engines
    // can hold ⇒ ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **SQLite attaches one file per site** ⇒ ⇒ ⇒ ⇒ and it has a limit of
    // ten attached databases ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so an instance with many sites
    // cannot use it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let scratch = scratch().join("source");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;
    let db = Db::open(&scratch.join("source.duckdb"), "512MB")?;

    // **The rows of each site** — so the biggest ones come first ⇒ ⇒ ⇒.
    let mut counted: Vec<(String, i64)> = Vec::new();
    for id in &sites {
        let file = root.join(id).join("website_event.parquet");
        let escaped = file.to_string_lossy().replace('\'', "''");
        let rows = db.with_read(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT count(*) FROM read_parquet('{escaped}')"
            ))?;
            let mut rows = stmt.query([])?;
            let row = rows.next()?;
            Ok(match row {
                Some(row) => row.get(0)?,
                None => 0i64,
            })
        })?;
        counted.push((id.clone(), rows));
    }
    counted.sort_by_key(|(_, rows)| std::cmp::Reverse(*rows));
    let wanted: usize = std::env::var("SITES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4);
    sites = counted
        .into_iter()
        .take(wanted)
        .map(|(id, rows)| {
            println!("  {id}   {rows} rows");
            id
        })
        .collect();

    for id in &sites {
        let file = root.join(id).join("website_event.parquet");
        let escaped = file.to_string_lossy().replace('\'', "''");
        // **The site's file** — the rows land where the product keeps them.
        db.with_write(|conn| {
            conn.execute_batch(&format!(
                "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, \
                                      region_header, settings) \
                 SELECT '{id}', 'Imported', NULL, now(), now(), 0, NULL, NULL \
                 WHERE NOT EXISTS (SELECT 1 FROM website WHERE id = '{id}');"
            ))
            .map_err(|e| anyhow::anyhow!("{e}"))
        })?;
        db.ensure_site(id)?;
        let alias = db.ensure_site(id)?;
        db.with_write(|conn| {
            conn.execute_batch(&format!(
                "INSERT INTO {alias}.website_event SELECT * FROM read_parquet('{escaped}')"
            ))
            .map_err(|e| anyhow::anyhow!("{e}"))
        })?;
        println!("  {id}   read");
    }

    for id in &sites {
        let rows = db.rows(id)?;
        for row in rows {
            out.push(row.hit);
        }
    }
    Ok(out)
}

/// **The size of a directory's files** — the two file engines.
fn instance_bytes(directory: &Path) -> (u64, u64) {
    // **The site's files** — the rows live there ⇒ ⇒ ⇒ — and the main file
    // beside them (the sites and the bookkeeping) ⇒ ⇒ ⇒ ⇒.
    let mut facts = 0;
    let mut rest = 0;
    if let Ok(entries) = std::fs::read_dir(directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                facts += bytes_of(&path);
            } else {
                rest += bytes_of(&path);
            }
        }
    }
    (facts, rest)
}

fn main() -> anyhow::Result<()> {
    let rows = read_the_corpus()?;
    let count = rows.len();
    println!("\n{count} rows, from {}\n", corpus().display());

    let scratch = scratch();
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;

    // **The sites** — the rows belong to them ⇒ ⇒ ⇒ and the engines need
    // them registered ⇒ ⇒ ⇒ ⇒.
    let mut websites: Vec<String> = Vec::new();
    for row in &rows {
        if !websites.contains(&row.website_id) {
            websites.push(row.website_id.clone());
        }
    }
    for id in &websites {
        println!("  the site {id}");
    }

    let mut sizes: Vec<(&str, u64, u64)> = Vec::new();

    // ---------------------------------------------------------------- DuckDB
    let duck_dir = scratch.join("duckdb");
    std::fs::create_dir_all(&duck_dir)?;
    let duck = Db::open(&duck_dir.join("sumimi.duckdb"), "512MB")?;
    for id in &websites {
        duck.create_website(id, None, 0, None, sumimi::service::db::NO_ORG)?;
        duck.ensure_site(id)?;
    }
    let started = std::time::Instant::now();
    write_in_batches(&duck, &rows)?;
    println!("  DuckDB   wrote in {:.1} s", started.elapsed().as_secs_f64());
    // **And it is closed** ⇒ ⇒ ⇒ — the file is measured with the rows in it,
    // not with them still in the log beside it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    drop(duck);
    let (duck_facts, duck_rest) = instance_bytes(&duck_dir);
    sizes.push(("DuckDB", duck_facts, duck_rest));

    // ---------------------------------------------------------------- SQLite
    let sqlite_dir = scratch.join("sqlite");
    std::fs::create_dir_all(&sqlite_dir)?;
    let sqlite = SqliteBackend::open(&sqlite_dir.join("sumimi.sqlite"))?;
    for id in &websites {
        sqlite.create_website(id, None, 0, None, sumimi::service::db::NO_ORG)?;
    }
    let started = std::time::Instant::now();
    write_in_batches(&sqlite, &rows)?;
    println!("  SQLite   wrote in {:.1} s", started.elapsed().as_secs_f64());
    drop(sqlite);
    let (sqlite_facts, sqlite_rest) = instance_bytes(&sqlite_dir);
    sizes.push(("SQLite", sqlite_facts, sqlite_rest));

    // ----------------------------------------------------------- PostgreSQL
    if let Ok(url) = std::env::var("SUMIMI_TEST_PG") {
        let url = sibling(&url, "sumimi_engine_sizes");
        let runtime = tokio::runtime::Runtime::new()?;
        runtime.block_on(async {
            let Ok((client, connection)) =
                tokio_postgres::connect(&sibling(&url, "postgres"), tokio_postgres::NoTls).await
            else {
                return;
            };
            tokio::spawn(async move {
                let _ = connection.await;
            });
            let _ = client
                .batch_execute("CREATE DATABASE sumimi_engine_sizes")
                .await;
        });
        let pg = PostgresBackend::connect(&url)?;
        pg.reset()?;
        for id in &websites {
            pg.create_website(id, None, 0, None, &pg.default_org())?;
        }
        let started = std::time::Instant::now();
        write_in_batches(&pg, &rows)?;
        println!("  PostgreSQL   wrote in {:.1} s", started.elapsed().as_secs_f64());
        let bytes = pg.table_size_bytes()?;
        sizes.push(("PostgreSQL", bytes, 0));
    }

    // ------------------------------------------------------------ ClickHouse
    if let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") {
        let ch_dir = scratch.join("clickhouse");
        std::fs::create_dir_all(&ch_dir)?;
        let user = std::env::var("SUMIMI_TEST_CLICKHOUSE_USER").ok();
        let password = std::env::var("SUMIMI_TEST_CLICKHOUSE_PASSWORD").ok();
        let ch = ClickHouseBackend::connect(
            &url,
            "sumimi_engine_sizes",
            &ch_dir,
            user.as_deref(),
            password.as_deref(),
        )?;
        ch.reset()?;
        for id in &websites {
            ch.create_website(id, None, 0, None, &ch.default_org())?;
        }
        let started = std::time::Instant::now();
        write_in_batches(&ch, &rows)?;
        println!("  ClickHouse   wrote in {:.1} s", started.elapsed().as_secs_f64());
        let bytes = ch.size_bytes()?;
        sizes.push(("ClickHouse", bytes, 0));
    }

    // ------------------------------------------------------------------ 表
    println!("\n| engine | the rows take | every row | against DuckDB |");
    println!("|---|---|---:|---:|");
    let duck_bytes = sizes.first().map(|(_, facts, _)| *facts).unwrap_or(0);
    for (name, facts, rest) in &sizes {
        let per_row = *facts as f64 / count as f64;
        let ratio = if *facts == 0 {
            0.0
        } else {
            *facts as f64 / duck_bytes as f64
        };
        let extra = if *rest > 0 {
            format!(" (+{rest} B of the main file)")
        } else {
            String::new()
        };
        println!("| {name} | {facts} B{extra} | {per_row:.2} B | {ratio:.2}× |");
    }
    println!("\n({count} rows)");
    Ok(())
}

/// **The rows go in batches** — the product's own batch size ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **One message with seven million rows does not fit** ⇒ ⇒ ⇒ (the
/// PostgreSQL server says "message length overflow")⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn write_in_batches(storage: &dyn Storage, rows: &[Hit]) -> anyhow::Result<()> {
    let batch = sumimi::service::writer::DEFAULT_MAX_BATCH;
    for chunk in rows.chunks(batch) {
        storage.write_batch(chunk)?;
    }
    Ok(())
}

/// The URL of the database next to this one.
fn sibling(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}
