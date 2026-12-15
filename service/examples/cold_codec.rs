//! The cold tier's bytes: **the codec and the column encodings.**
//!
//! The shards are written by the engine the product ships. This reads a real
//! shard and writes it back out with the other codecs, so the choice is made
//! on numbers — and it checks the field ids, because a rewrite that loses them
//! is not a rewrite that can be used.
//!
//! ```bash
//! cargo run --release --example cold_codec -p sumimi-service -- <a shard>
//! ```

use duckdb::Connection;

fn main() -> anyhow::Result<()> {
    let shard = std::env::args().nth(1).expect("a shard to read");
    let dir = std::env::temp_dir().join("sumimi-cold-codec");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;

    let conn = Connection::open(dir.join("cold.duckdb"))?;
    let rows: i64 = conn.query_row(
        "SELECT count(*) FROM read_parquet(?1)",
        duckdb::params![shard.as_str()],
        |row| row.get(0),
    )?;

    let original = std::fs::metadata(&shard)?.len();
    println!("the shard as it is      {original:>12} B  {:6.2} B/row", original as f64 / rows as f64);
    println!("rows                   {rows:>12}");

    for (name, codec) in [("snappy", "SNAPPY"), ("zstd", "ZSTD")] {
        let out = dir.join(format!("{name}.parquet"));
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM read_parquet('{shard}')) TO '{}' (FORMAT PARQUET, COMPRESSION {codec})",
            out.display()
        ))?;
        let size = std::fs::metadata(&out)?.len();

        // **The field ids** — the nested ids are read by name, so a file
        // without them reads as empty values.
        let ids: i64 = conn.query_row(
            "SELECT count(*) FROM parquet_metadata(?1) WHERE path_in_schema LIKE '%field_id%'",
            duckdb::params![out.to_string_lossy().as_ref()],
            |row| row.get(0),
        )?;
        let orig_ids: i64 = conn.query_row(
            "SELECT count(*) FROM parquet_metadata(?1) WHERE path_in_schema LIKE '%field_id%'",
            duckdb::params![shard.as_str()],
            |row| row.get(0),
        )?;

        println!(
            "rewritten · {name:<6}      {size:>12} B  {:6.2} B/row  ({:+.1}%)  the field ids: {}",
            size as f64 / rows as f64,
            100.0 * (1.0 - size as f64 / original as f64),
            if ids == 0 && orig_ids > 0 {
                "LOST"
            } else {
                "kept"
            }
        );
    }

    // **The unit of the time columns** — microseconds today, and the lever
    // the storage notes point at.
    let ms = dir.join("ms.parquet");
    conn.execute_batch(&format!(
        "COPY (SELECT * REPLACE (created_at::TIMESTAMP_MS AS created_at,
                                  session_start::TIMESTAMP_MS AS session_start)
                FROM read_parquet('{shard}')) TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD)",
        ms.display()
    ))?;
    let size = std::fs::metadata(&ms)?.len();
    println!(
        "the time columns in ms  {size:>12} B  {:6.2} B/row  ({:+.1}%)",
        size as f64 / rows as f64,
        100.0 * (1.0 - size as f64 / original as f64)
    );

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
