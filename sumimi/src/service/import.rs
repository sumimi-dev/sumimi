//! **Install a corpus — a directory of Parquet files, one per site — into an
//! instance.**
//!
//! **The rows land in standard Iceberg tables** — one per site — the same
//! place `migrate` puts them, and the same place the rows that age out go
//! ⇒ ⇒ the reports read them (the cold tier is read as one table with the hot
//! rows) and any Iceberg reader reads them too.
//!
//! **The site comes from the directory** — the directory is the site's id, and
//! the file's own `website_id` has to agree with it ⇒ ⇒ a file in the wrong
//! place would put the rows under the wrong site, and that is not a thing to
//! discover in a report.
//!
//! **The names come from the manifest** — the corpus says what its sites are
//! called, and a site called "Imported" is a site nobody recognises.
//!
//! **A second run replaces the site** — the cold tier's writer drops the
//! table that is there and writes the file again ⇒ ⇒ so an import can be run
//! twice without doubling the rows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use chrono::NaiveDateTime;

use crate::service::pool::Db;

/// What an import did.
#[derive(Debug, Clone)]
pub struct Corpus {
    /// The sites, in the order the directories are in.
    pub sites: Vec<Site>,
    /// How many rows were written.
    pub rows: i64,
    /// The window the rows are in.
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    /// The bytes of the files that were read.
    pub source_bytes: u64,
    /// The bytes of the cold tier afterwards.
    pub cold_bytes: u64,
}

/// One site of the corpus.
#[derive(Debug, Clone)]
pub struct Site {
    /// The site's id — the name of its directory.
    pub id: String,
    /// The name the manifest gives it.
    pub name: String,
    /// How many rows it has.
    pub rows: i64,
    /// The bytes its cold table takes.
    pub bytes: u64,
}

/// **The sites of a corpus** — the directories under it, in order.
///
/// **The caller needs them before the database is open** ⇒ ⇒ the org's own
/// map says which folder each site's file is in ⇒ ⇒ and a site that is not
/// in the map has no folder.
pub fn sites(directory: &Path) -> Result<Vec<String>> {
    let mut directories: Vec<PathBuf> = std::fs::read_dir(directory)
        .with_context(|| format!("reading {}", directory.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();
    Ok(directories
        .iter()
        .filter_map(|path| path.file_name().map(|name| name.to_string_lossy().to_string()))
        .collect())
}

/// **The names of the sites** — the manifest says what they are called.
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

/// The bytes of a file.
fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// The bytes of a directory, and of everything under it.
pub fn size_of_tree(path: &Path) -> u64 {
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

/// **Install a corpus into the instance's data plane.**
///
/// **The org** — every site of the corpus belongs to it ⇒ ⇒ the rows land in
/// the org's own folder, the same place the server puts them.
pub fn corpus(db: &Db, org: &str, directory: &Path) -> Result<Corpus> {
    let manifest = names(&directory.join("manifest.json"));
    let directories = sites(directory)?;

    let mut report = Corpus {
        sites: Vec::new(),
        rows: 0,
        start: chrono::Utc::now().naive_utc(),
        end: chrono::Utc::now().naive_utc(),
        source_bytes: 0,
        cold_bytes: 0,
    };

    for site in &directories {
        let file = directory.join(site).join("website_event.parquet");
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
                .map_err(|err| anyhow!("{err}"))?;
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT DISTINCT website_id::VARCHAR FROM read_parquet('{escaped}')"
                ))
                .map_err(|err| anyhow!("{err}"))?;
            let ids = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|err| anyhow!("{err}"))?
                .collect::<Result<Vec<String>, _>>()
                .map_err(|err| anyhow!("{err}"))?;
            Ok((rows, ids))
        })?;
        if ids.iter().any(|id| id != site) {
            anyhow::bail!(
                "the file of {site} carries the rows of {ids:?} — the directory and the file disagree"
            );
        }

        // **The site is registered** under its own id, in the org, with the
        // name the manifest gives it.
        let (name, domain) = manifest
            .get(site)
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
                org = org.replace('\'', "''"),
            ))
            .map_err(|err| anyhow!("{err}"))
        })?;
        db.set_org(site, org);
        db.ensure_site(site)?;

        // **The rows go into the cold tier** — one Iceberg table per site.
        let source = format!("SELECT * FROM read_parquet('{escaped}')");
        let rows = db.with_write(|conn| {
            crate::service::cold::write_iceberg(conn, db.cold(), site, "website_event", &source)
        })?;
        report.rows += rows;
        report.source_bytes += size_of(&file);

        let bytes = size_of_tree(&db.cold().iceberg_table_dir(site, "website_event"));
        report.cold_bytes += bytes;
        report.sites.push(Site {
            id: site.clone(),
            name,
            rows: rows_in_file,
            bytes,
        });
    }

    if report.sites.is_empty() {
        anyhow::bail!(
            "there is no corpus in {} — a corpus is a directory with one directory per site",
            directory.display()
        );
    }

    // **The window the rows are in** — read out of the source, because the
    // instance keeps one table per site and the corpus is many.
    let glob = directory.join("*/website_event.parquet");
    let escaped = glob.to_string_lossy().replace('\'', "''");
    let (start, end): (NaiveDateTime, NaiveDateTime) = db.with_read(|conn| {
        conn.query_row(
            &format!("SELECT min(created_at), max(created_at) FROM read_parquet('{escaped}')"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| anyhow!("{err}"))
    })?;
    report.start = start;
    report.end = end;

    Ok(report)
}
