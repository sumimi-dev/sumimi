//! **Can this build load a shipped extension?** — the dlopen path.
//!
//! The Parquet path is statically linked into the core, so it proves nothing about
//! `dlopen`. `httpfs` is a separate file, built by DuckDB's own toolchain ⇒ ⇒ ⇒ so
//! loading it is where a core and an extension that disagree on the C++ runtime
//! die.
//!
//! ```bash
//! SUMIMI_EXTENSIONS_DIR=dist/sumimi-v0.19.1-Darwin-arm64/extensions \
//!   cargo run --release --example ext_probe -p sumimi-service
//! ```

use duckdb::Connection;

fn main() -> anyhow::Result<()> {
    let directory = std::env::var("SUMIMI_EXTENSIONS_DIR").unwrap_or_default();
    let path = std::path::Path::new(&directory).join("httpfs.duckdb_extension.gz");
    println!("extension: {}", path.display());

    let conn = Connection::open_in_memory()?;
    // **A clean extension directory** — otherwise the one already installed from
    // DuckDB's repository is loaded instead of the shipped file.
    let dir = std::env::temp_dir().join("sumimi-ext-probe-extdir");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    conn.execute_batch(&format!(
        "SET extension_directory='{}'",
        dir.to_string_lossy().replace('\'', "''")
    ))?;
    println!("extension dir: {}", dir.display());

    // **Which DuckDB was linked** — the prebuilt says which version it was
    // compiled from, and an extension is built for one DuckDB version. The
    // reference also loads the prebuilt crate, which is where the link
    // instructions for a library that was compiled elsewhere live.
    #[cfg(feature = "duckdb-prebuilt")]
    println!(
        "linked against the prebuilt of DuckDB {} — inside: {}",
        prebuilt_duckdb::version(),
        prebuilt_duckdb::features()
    );

    let install = conn.execute_batch(&format!(
        "INSTALL '{}'",
        path.to_string_lossy().replace('\'', "''")
    ));
    match &install {
        Ok(()) => println!("install: ok"),
        Err(e) => println!("install: FAILED — {e}"),
    }
    let load = conn.execute_batch("LOAD httpfs");
    match &load {
        Ok(()) => println!("load: ok"),
        Err(e) => println!("load: FAILED — {e}"),
    }
    let loaded: Vec<String> = conn
        .prepare("SELECT extension_name FROM duckdb_extensions() WHERE loaded")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    println!("loaded: {loaded:?}");

    let mut statement = conn.prepare(
        "SELECT extension_name, installed, install_mode FROM duckdb_extensions() \
         WHERE extension_name IN ('parquet', 'httpfs', 'core_functions') \
         ORDER BY extension_name",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (name, installed, mode) = row?;
        println!("  {name:16} installed={installed} mode={mode}");
    }
    Ok(())
}
