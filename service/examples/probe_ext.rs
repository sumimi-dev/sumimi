//! probe: can the iceberg extension be loaded?
fn main() -> anyhow::Result<()> {
    let conn = duckdb::Connection::open_in_memory()?;
    match conn.execute_batch("INSTALL iceberg FROM community; LOAD iceberg;") {
        Ok(()) => println!("iceberg extension loaded"),
        Err(e) => println!("iceberg extension failed: {e}"),
    }
    Ok(())
}
