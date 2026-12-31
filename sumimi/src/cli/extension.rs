//! **The DuckDB extensions** — the ones that are not inside the binary.
//!
//! **Why a command** — the package does not carry the extension files. The
//! `httpfs` one is only needed by a remote cold tier (s3 and https), and it
//! was 8.5 MB on Linux and 17.4 MB on Windows. A box that reads a remote cold
//! tier fetches it once, with this command; a box that does not never pays
//! for it.
//!
//! **Where it lands** — DuckDB's own extension directory
//! (`~/.duckdb/extensions/<version>/<platform>/`). That directory is per user
//! and not per database, so the instance finds the extension without being
//! told where it is — the same extension, the same engine version.

use anyhow::{Context, Result};
use duckdb::Connection;

/// One extension, as DuckDB reports it.
#[derive(Debug, Clone)]
pub struct Extension {
    /// The extension's name, for example `httpfs`.
    pub name: String,
    /// Whether the file is there.
    pub installed: bool,
    /// Whether it is loaded in this session.
    pub loaded: bool,
    /// How it is loaded: `STATICALLY_LINKED`, `INSTALLED`, `DYNAMICALLY_LOADED`...
    pub install_mode: String,
}

/// The extensions this engine knows about.
///
/// The list comes from the engine itself, so it says what is compiled in
/// (`parquet` is) and what was fetched (`httpfs`, when it was).
pub fn list() -> Result<Vec<Extension>> {
    let conn = Connection::open_in_memory().context("opening DuckDB")?;
    let mut statement = conn
        .prepare(
            "SELECT extension_name, installed, loaded, install_mode \
             FROM duckdb_extensions() ORDER BY extension_name",
        )
        .context("asking DuckDB for its extensions")?;
    let rows = statement
        .query_map([], |row| {
            Ok(Extension {
                name: row.get(0)?,
                installed: row.get(1)?,
                loaded: row.get(2)?,
                install_mode: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            })
        })
        .context("reading the extensions")?;
    let mut extensions = Vec::new();
    for row in rows {
        extensions.push(row.context("reading one extension")?);
    }
    Ok(extensions)
}

/// Download an extension and load it.
///
/// **DuckDB's own installer** — it fetches the file that matches the engine
/// that is linked, and puts it in the extension directory. An extension is
/// built for one DuckDB version, so asking the engine is the only way to get
/// the right one.
pub fn install(name: &str) -> Result<()> {
    let conn = Connection::open_in_memory().context("opening DuckDB")?;
    conn.execute_batch(&format!("INSTALL {name}"))
        .with_context(|| format!("downloading the {name} extension"))?;
    conn.execute_batch(&format!("LOAD {name}"))
        .with_context(|| format!("loading the {name} extension"))?;
    Ok(())
}
