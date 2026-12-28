//! **The same content, compressed two ways** — the fair comparison.
//!
//! The other experiment writes the parsed rows as parquet and measures the
//! file. This one writes the same rows as newline-delimited JSON, so `xz`
//! can have them: the two numbers are then about the same bytes — what a
//! columnar layout costs against what a general-purpose compressor costs.
//!
//! ```bash
//! cargo run --release --example agent_xz_same -p sumimi-service -- \
//!     /tmp/agent-exp/block_zstd.parquet /tmp/agent-exp/rows.jsonl
//! xz -9 -k /tmp/agent-exp/rows.jsonl
//! ```

use anyhow::Result;
use duckdb::Connection;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source = args.next().unwrap_or_default();
    let target = args.next().unwrap_or_else(|| "/tmp/rows.jsonl".to_string());
    let conn = Connection::open_in_memory()?;
    let sql = format!(
        "COPY (SELECT * FROM read_parquet('{}')) TO '{}' (FORMAT JSON, ARRAY false)",
        source, target
    );
    conn.execute_batch(&sql)?;
    println!("wrote {target}");
    Ok(())
}
