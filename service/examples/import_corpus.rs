//! **Import a corpus — a directory of Parquet files, one per site — into an instance.**
//!
//! **The rows land in standard Iceberg tables** — one per site — the same place
//! `import_cold` puts them, and the same place the rows that age out go
//! ⇒ ⇒ the reports read them (the cold tier is read as one table with the hot
//! rows) and any Iceberg reader reads them too.
//!
//! ```bash
//! cargo run --release --example import_corpus -p sumimi-service -- \
//!     --instance /tmp/corpus-instance \
//!     --dir ~/.x-repo/github.com/sumimi-dev/corpus/corpus/v1
//! ```
//!
//! **The instance is built the way the server builds it** ⇒ ⇒ the control
//! plane, the org, and the data file under the name `Paths::new` gives it
//! ⇒ ⇒ the server finds the rows where they were put ⇒ ⇒ ⇒ — an import that
//! writes beside the file the server opens is an import the server does not
//! see ⇒ ⇒ ⇒.
//!
//! **The site comes from the directory** — the directory is the site's id, and
//! the file's own `website_id` has to agree with it ⇒ ⇒ a file in the wrong
//! place would put the rows under the wrong site, and that is not a thing to
//! discover in a report.
//!
//! **The names come from the manifest** — the corpus says what its sites are
//! called, and a site called "Imported" is a site nobody recognises.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sumimi_service::db::Orgs;
use sumimi_service::pool::Db;
use sumimi_service::storage::{Dimension, ReportQuery, Storage, TimeRange};

/// The instance the rows go into.
fn instance() -> PathBuf {
    std::env::var("IMPORT_INSTANCE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/sumimi-corpus"))
}

/// The corpus: a directory with one directory per site.
fn directory() -> PathBuf {
    std::env::var("IMPORT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/corpus/v1"))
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

/// The names of the sites, from the manifest the corpus carries.
fn names(manifest: &Path) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return out;
    };
    // The manifest is JSON, and there is no JSON reader in reach from here —
    // the three fields we want are read out of the text.
    for chunk in text.split("\"website_id\":").skip(1) {
        let id = chunk.split('"').nth(1).unwrap_or_default().to_string();
        let name = chunk
            .split("\"name\":")
            .nth(1)
            .and_then(|rest| rest.split('"').nth(1))
            .unwrap_or_default()
            .to_string();
        let domain = chunk
            .split("\"domain\":")
            .nth(1)
            .and_then(|rest| rest.split('"').nth(1))
            .unwrap_or_default()
            .to_string();
        if !id.is_empty() {
            out.insert(id, (name, domain));
        }
    }
    out
}

fn main() -> anyhow::Result<()> {
    let instance = instance();
    let corpus = directory();

    let _ = std::fs::remove_dir_all(&instance);
    std::fs::create_dir_all(&instance)?;

    // **The paths the server uses** — the instance directory, the data file
    // and the control plane ⇒ ⇒ the import writes where the server reads.
    let paths = sumimi_service::config::Paths::new(Some(instance.clone()), None, "duckdb");
    paths.prepare()?;

    // **The control plane, and the org** — the same one the server will use
    // (the server takes the first team, and makes one when there is none)
    // ⇒ ⇒ the rows land in the org's own folder, and the server finds them
    // there.
    let control = sumimi_service::instance::SqliteInstance::open(&paths.instance)?;
    let org = match control.teams()?.into_iter().next() {
        Some(org) => org,
        None => control.create_team("admin")?,
    };
    println!("--- the instance ---");
    println!("  {}", instance.display());
    println!("  the org: {}", org.id);

    let sites = names(&corpus.join("manifest.json"));

    // **The sites of the corpus** — the directories, in order.
    let mut directories: Vec<PathBuf> = std::fs::read_dir(&corpus)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();

    // **The orgs** — every site of the corpus belongs to the instance's own
    // org ⇒ ⇒ the files and the shards go into that org's folder.
    let mut orgs = Orgs {
        default: org.id.clone(),
        ..Default::default()
    };
    for directory_path in &directories {
        let site = directory_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        orgs.sites.insert(site, org.id.clone());
    }

    let db = Db::open_with(&paths.data, "4GB", "32MB", "2GB", 0, &orgs)?;

    println!("--- the corpus ---");
    println!("  {}", corpus.display());

    let mut written: i64 = 0;
    let mut source_bytes: u64 = 0;
    let mut biggest: Option<(String, i64)> = None;

    for directory_path in &directories {
        let site = directory_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let file = directory_path.join("website_event.parquet");
        if !file.exists() {
            continue;
        }
        let escaped = file.to_string_lossy().replace('\'', "''");

        // **The site in the file has to be the site of the directory** ⇒ ⇒
        // the rows go where they say they go, and a file in the wrong place
        // is caught here and not in a report.
        let (rows_in_file, ids): (i64, Vec<String>) = db.with_read(|conn| {
            let rows: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM read_parquet('{escaped}')"),
                    [],
                    |row| row.get(0),
                )
                .map_err(|err| anyhow::anyhow!("{err}"))?;
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT DISTINCT website_id::VARCHAR FROM read_parquet('{escaped}')"
                ))
                .map_err(|err| anyhow::anyhow!("{err}"))?;
            let ids = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|err| anyhow::anyhow!("{err}"))?
                .collect::<Result<Vec<String>, _>>()
                .map_err(|err| anyhow::anyhow!("{err}"))?;
            Ok((rows, ids))
        })?;
        if ids.iter().any(|id| id != &site) {
            anyhow::bail!(
                "the file of {site} carries the rows of {ids:?} — the directory and the file disagree"
            );
        }

        // **The site is registered** under its own id, in the org, with the
        // name the manifest gives it.
        let (name, domain) = sites
            .get(&site)
            .cloned()
            .unwrap_or_else(|| ("Corpus".to_string(), String::new()));
        let domain = if domain.is_empty() {
            "NULL".to_string()
        } else {
            format!("'{domain}'")
        };
        db.with_write(|conn| {
            conn.execute_batch(&format!(
                "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, \
                                      region_header, settings, org_id) \
                 SELECT '{site}', '{name}', {domain}, now(), now(), 0, NULL, NULL, '{org}' \
                 WHERE NOT EXISTS (SELECT 1 FROM website WHERE id = '{site}');",
                site = site.replace('\'', "''"),
                name = name.replace('\'', "''"),
                org = org.id.replace('\'', "''"),
            ))
            .map_err(|err| anyhow::anyhow!("{err}"))
        })?;
        db.set_org(&site, &org.id);
        db.ensure_site(&site)?;

        // **The rows go into the cold tier** — one Iceberg table per site.
        let source = format!("SELECT * FROM read_parquet('{escaped}')");
        let rows = db.with_write(|conn| {
            sumimi_service::cold::write_iceberg(conn, db.cold(), &site, "website_event", &source)
        })?;
        written += rows;
        source_bytes += size_of(&file);

        let bytes = size_of_tree(&db.cold().iceberg_table_dir(&site, "website_event"));
        println!("  {site}   {rows_in_file} rows   {bytes} B   {name}");
        if biggest.as_ref().map(|(_, n)| rows > *n).unwrap_or(true) {
            biggest = Some((site.clone(), rows));
        }
    }

    // **The window the rows are in** — read out of the source, because the
    // instance keeps one table per site and the corpus is many.
    let glob = corpus.join("*/website_event.parquet");
    let escaped = glob.to_string_lossy().replace('\'', "''");
    let (start, end): (chrono::NaiveDateTime, chrono::NaiveDateTime) = db.with_read(|conn| {
        conn.query_row(
            &format!("SELECT min(created_at), max(created_at) FROM read_parquet('{escaped}')"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| anyhow::anyhow!("{err}"))
    })?;

    let cold = size_of_tree(db.cold().root());
    let hot = size_of(&paths.data);
    println!("--- the corpus, in the instance ---");
    println!("rows            {written}");
    println!("window          {start} .. {end}");
    println!("source bytes    {source_bytes} B");
    println!(
        "cold tier       {cold} B   ({:.1} B/row)",
        cold as f64 / written.max(1) as f64
    );
    println!("hot file        {hot} B");

    // **The numbers a dashboard asks for** — they come from the cold tier.
    let Some((website_id, _)) = biggest else {
        anyhow::bail!("the corpus has no rows");
    };
    let query = ReportQuery::new(
        &website_id,
        TimeRange {
            start: start - chrono::Duration::days(1),
            end: end + chrono::Duration::days(1),
        },
    );
    let summary = db.summary(&query)?;
    println!("--- the summary ({website_id}) ---");
    println!("page views      {}", summary.pageviews);
    println!("visitors        {}", summary.visitors);
    println!("sessions        {}", summary.views);
    println!("bounces         {}", summary.bounces);
    println!("avg duration    {:.2} s", summary.visit_duration);

    for (name, dimension) in [
        ("the top pages", Dimension::Url),
        ("the regions", Dimension::Region),
        ("the cities", Dimension::City),
        ("the browsers", Dimension::Browser),
    ] {
        let rows = db.breakdown(&query, dimension)?;
        println!("--- {name} ({}) ---", rows.len());
        for row in rows.iter().take(5) {
            println!("  {:<28} {:>10}", row.name, row.value);
        }
    }

    Ok(())
}
