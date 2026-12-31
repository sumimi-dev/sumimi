//! **DuckDB 的写有多贵，那些旋钮能压多少。**
//!
//! The write path is the collector's life: the tracker sends 100 rows at a
//! time, and every batch is a transaction. **The question is where the time
//! goes** — and whether the knobs move it.
//!
//! **The knobs** (DuckDB's own settings, plus the ones the product already
//! has):
//!
//! | the knob | what it does |
//! |---|---|
//! | `checkpoint_threshold` | how big the WAL may grow before a checkpoint rewrites the row groups |
//! | `preserve_insertion_order` | whether the engine may reorder the rows on insert |
//! | the **compression** | what the row groups are compressed with (at the checkpoint) |
//! | the **memory limit** | how much the buffer manager keeps before it writes |
//! | `threads` | how many threads the engine uses |
//!
//! **The same traffic, the same write path** (`Storage::write_batch` — the
//! product's own), one variant at a time, each into a **fresh** database.
//!
//! **The machine is not quiet** ⇒ one run says nothing (the baseline itself
//! moved 50% between two runs) ⇒ ⇒ **the variants take turns** (the order
//! rotates) and the **median** of the rounds is the number.
//!
//! **One process per variant, on purpose**: `force_compression` is a **global**
//! setting ⇒ a variant that turns the compression off changes the ones that
//! run after it in the same process ⇒ ⇒ the whole table would be one
//! variant's numbers.
//!
//! ```bash
//! cargo build --release --example write_knobs -p sumimi-service
//! for round in 1 2 3 4 5; do
//!   for variant in 0 1 2 3 4; do
//!     ./target/release/examples/write_knobs $variant 1000000
//!   done
//! done
//! ```

use std::time::Instant;

use sumimi::service::models::Hit;
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::testing::dataset;

/// One variant of the settings.
struct Variant {
    /// The name.
    name: &'static str,
    /// The settings to apply after opening.
    settings: Vec<&'static str>,
    /// The memory limit.
    memory: &'static str,
    /// The number of threads (`0` = the product's own rule).
    threads: usize,
}

/// The variants — **the first one is what the product does today**.
///
/// **Only the rows that decide it** (the machine is noisy ⇒ every row costs a
/// round): the product's own, the WAL, the compression, and SQLite.
fn variants() -> Vec<Variant> {
    vec![
        Variant {
            name: "the product's own",
            settings: Vec::new(),
            memory: "256MB",
            threads: 0,
        },
        Variant {
            name: "the WAL may grow to 256 MB",
            settings: vec!["SET checkpoint_threshold='256MB'"],
            memory: "256MB",
            threads: 0,
        },
        Variant {
            name: "the compression is off",
            settings: vec!["SET force_compression='uncompressed'"],
            memory: "256MB",
            threads: 0,
        },
        Variant {
            name: "the WAL grows to 256 MB + the compression is off",
            settings: vec![
                "SET checkpoint_threshold='256MB'",
                "SET force_compression='uncompressed'",
            ],
            memory: "256MB",
            threads: 0,
        },
    ]
}

/// How many rounds each variant runs.
/// **One variant, one process.**
///
/// ```text
/// write_knobs <the variant's number> <the visits>
/// ```
///
/// **One process per variant, on purpose**: `force_compression` is a **global**
/// setting ⇒ a variant that turns the compression off changes the ones that
/// run after it in the same process ⇒ ⇒ the numbers of the whole table are
/// then one variant's numbers.
fn main() -> anyhow::Result<()> {
    let which: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let visits: i64 = std::env::args()
        .nth(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000);

    // **The traffic** — the same one the comparison uses.
    let site_ids: Vec<String> = (1..=3).map(|index| format!("site-{index}")).collect();
    let dataset = dataset::build(dataset::visitors_per_day_for(visits), &site_ids);
    let hits = dataset.hits.clone();

    let all = variants();
    if which == all.len() {
        // **SQLite** — the other store.
        let (per_row, size) = write_sqlite(&hits)?;
        println!(
            "sqlite\t{:.2}\t{:.1}\t{:.1}",
            per_row * hits.len() as f64,
            per_row * 1_000_000.0,
            size as f64 / 1e6
        );
        return Ok(());
    }
    let variant = &all[which];
    let (per_row, size) = write_duckdb(variant, &hits)?;
    println!(
        "{}\t{:.2}\t{:.1}\t{:.1}",
        variant.name,
        per_row * hits.len() as f64,
        per_row * 1_000_000.0,
        size as f64 / 1e6
    );
    Ok(())
}

/// Write the traffic once, with one variant's settings. The time per row and
/// the file's size.
fn write_duckdb(variant: &Variant, hits: &[Hit]) -> anyhow::Result<(f64, u64)> {
    let path = std::env::temp_dir().join(format!(
        "sumimi-write-knobs-{}.duckdb",
        variant.name.replace(' ', "-")
    ));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(sumimi::service::db::sites_dir(&path));

    let db = Db::open_with(&path, variant.memory, "256MB", "1GB", variant.threads, &sumimi::service::db::Orgs::default())?;
    for setting in &variant.settings {
        db.with_connection(|conn| {
            conn.execute_batch(setting)?;
            Ok(())
        })?;
    }
    let website = db.create_website("The Blog", Some("blog.example.com"), 0, None,sumimi::service::db::NO_ORG)?;
    let remapped = remap(hits, &website.id);

    let started = Instant::now();
    for chunk in remapped[..remapped.len() / 2].chunks(5_000) {
        db.write_batch(chunk)?;
    }
    for chunk in remapped[remapped.len() / 2..].chunks(100) {
        db.write_batch(chunk)?;
    }
    let seconds = started.elapsed().as_secs_f64();

    // **The size is measured after the checkpoint, and only the data files
    // count** — the WAL still holds the last rows before it, so a size taken
    // before a checkpoint says nothing about the data (it is why one run of
    // this measurement gave 722 MB for one variant and 250 MB for another).
    db.with_connection(|conn| {
        conn.execute_batch("CHECKPOINT;")?;
        let alias = sumimi::service::db::site_alias(&website.id);
        let _ = conn.execute_batch(&format!("FORCE CHECKPOINT {alias}"));
        Ok(())
    })?;
    let size = size_of(&path);
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(sumimi::service::db::sites_dir(&path));
    Ok((seconds / remapped.len() as f64, size))
}

/// The same write, into SQLite — the other store.
fn write_sqlite(hits: &[Hit]) -> anyhow::Result<(f64, u64)> {
    let path = std::env::temp_dir().join("sumimi-write-knobs-sqlite.sqlite");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(sumimi::service::db::sites_dir(&path));

    let backend = sumimi::service::sqlite::SqliteBackend::open(&path)?;
    let website = backend.create_website("The Blog", Some("blog.example.com"), 0, None,sumimi::service::db::NO_ORG)?;
    let remapped = remap(hits, &website.id);

    let started = Instant::now();
    for chunk in remapped[..remapped.len() / 2].chunks(5_000) {
        backend.write_batch(chunk)?;
    }
    for chunk in remapped[remapped.len() / 2..].chunks(100) {
        backend.write_batch(chunk)?;
    }
    let seconds = started.elapsed().as_secs_f64();

    let size = size_of(&path);
    drop(backend);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(sumimi::service::db::sites_dir(&path));
    Ok((seconds / remapped.len() as f64, size))
}

/// The traffic, with the site's id the backend gave it.
fn remap(hits: &[Hit], website_id: &str) -> Vec<Hit> {
    let mut remapped = hits.to_vec();
    for hit in remapped.iter_mut() {
        hit.website_id = website_id.to_string();
    }
    remapped
}

/// The bytes of the file and the files beside it.
fn size_of(path: &std::path::Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    let mut sites = path.as_os_str().to_os_string();
    sites.push(".sites");
    stack.push(std::path::PathBuf::from(sites));
    while let Some(current) = stack.pop() {
        let Ok(meta) = std::fs::metadata(&current) else {
            continue;
        };
        if meta.is_file() {
            // **The WAL is not the data** — it is the rows that have not
            // been written into the file yet.
            if !current.to_string_lossy().ends_with(".wal") {
                total += meta.len();
            }
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            stack.push(entry.path());
        }
    }
    total
}
