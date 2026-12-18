//! **Can this build write Parquet?** — the one question a cross-built DuckDB
//! has to answer yes to.
//!
//! The cold tier seals its shards with `COPY … TO … (FORMAT PARQUET)`, and the
//! parquet extension is **loaded at run time** ⇒ ⇒ ⇒ so a build whose DuckDB
//! and whose extensions disagree on the C++ ABI dies right there ⇒ ⇒ ⇒ ⇒.
//!
//! **Run this against a cross-built artefact before shipping it** ⇒ ⇒ ⇒:
//!
//! ```bash
//! cargo run --release --example parquet_probe -p sumimi-service
//! ```
//!
//! It says what it did, and it fails loudly ⇒ ⇒ ⇒ (the exit code is not zero
//! when the copy did not happen ⇒ ⇒ ⇒).

use duckdb::Connection;

fn main() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join("sumimi-parquet-probe.duckdb");
    let out = std::env::temp_dir().join("sumimi-parquet-probe.parquet");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);

    let conn = Connection::open(&path)?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb {version}");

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

    conn.execute_batch("CREATE TABLE probe (id BIGINT, name VARCHAR, amount DOUBLE)")?;
    conn.execute_batch(
        "INSERT INTO probe SELECT i, 'row-' || i, i / 7.0 FROM range(100000) t(i)",
    )?;

    // **The extensions that are there** — the parquet one is loaded on demand.
    let loaded: Vec<String> = conn
        .prepare("SELECT extension_name FROM duckdb_extensions() WHERE loaded")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    println!("loaded before: {loaded:?}");

    println!("copying to {} …", out.display());
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM probe ORDER BY id) TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD)",
        out.to_string_lossy().replace('\'', "''")
    ))?;

    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!("wrote {size} B");

    let back: i64 = conn.query_row(
        "SELECT count(*) FROM read_parquet(?)",
        [out.to_string_lossy().to_string()],
        |row| row.get(0),
    )?;
    println!("read back {back} rows");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
    Ok(())
}
