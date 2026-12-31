//! **Why the parquet file was bigger than xz's blob** — and what closes the
//! gap.
//!
//! The first experiment wrote the parsed rows as parquet and measured
//! 180.1 MB, while `xz -9` on the same rows as newline-delimited JSON
//! measured 86.4 MB. Two questions came out of that:
//!
//! 1. **Was the writer's compression level the reason?** DuckDB's parquet
//!    writer takes `COMPRESSION_LEVEL`; the default is low. This one walks
//!    the levels and the row-group sizes, because the size of a row group
//!    decides how much repetition a page can see.
//!
//! 2. **Does the data carry repetition?** The rows are blocks of a
//!    conversation, and the same long text shows up in several session files
//!    (a resumed or compacted session copies its history). This one measures
//!    the repetition — how many bytes are a second copy of something already
//!    there — and then builds the layout that removes it: the texts go into
//!    their own table, addressed by a hash, and the block table keeps the
//!    address.
//!
//! It reads the rows the first experiment wrote, so nothing is parsed twice.
//!
//! ```bash
//! cargo run --release --example agent_layout_exp -p sumimi-service -- \
//!     /tmp/agent-exp/block_zstd.parquet /tmp/agent-exp
//! ```

use anyhow::Result;
use duckdb::Connection;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source = args
        .next()
        .unwrap_or_else(|| "/tmp/agent-exp/block_zstd.parquet".to_string());
    let out = PathBuf::from(args.next().unwrap_or_else(|| "/tmp/agent-exp".to_string()));
    fs::create_dir_all(&out)?;

    let conn = Connection::open_in_memory()?;
    conn.execute_batch(&format!(
        "CREATE VIEW block AS SELECT * FROM read_parquet('{source}')"
    ))?;

    let rows: i64 = scalar(&conn, "SELECT count(*) FROM block")?;
    println!("== the rows");
    println!("  rows      {rows}");

    // ---- how much repetition is there? ----------------------------------
    println!("\n== the repetition (the bytes that are a second copy)");
    let mut report = String::new();
    for (col, total_sql, distinct_sql) in [
        (
            "text",
            "SELECT sum(length(text)) FROM block WHERE text IS NOT NULL",
            "SELECT sum(length(d)) FROM (SELECT DISTINCT text d FROM block WHERE text IS NOT NULL)",
        ),
        (
            "in_cmd",
            "SELECT sum(length(in_cmd)) FROM block WHERE in_cmd IS NOT NULL",
            "SELECT sum(length(d)) FROM (SELECT DISTINCT in_cmd d FROM block WHERE in_cmd IS NOT NULL)",
        ),
        (
            "in_extra",
            "SELECT sum(length(in_extra)) FROM block WHERE in_extra IS NOT NULL",
            "SELECT sum(length(d)) FROM (SELECT DISTINCT in_extra d FROM block WHERE in_extra IS NOT NULL)",
        ),
        (
            "block_id",
            "SELECT sum(length(block_id)) FROM block WHERE block_id IS NOT NULL AND block_id<>''",
            "SELECT sum(length(d)) FROM (SELECT DISTINCT block_id d FROM block WHERE block_id IS NOT NULL AND block_id<>'')",
        ),
        (
            "msg_uuid",
            "SELECT sum(length(msg_uuid)) FROM block WHERE msg_uuid IS NOT NULL",
            "SELECT sum(length(d)) FROM (SELECT DISTINCT msg_uuid d FROM block WHERE msg_uuid IS NOT NULL)",
        ),
    ] {
        let total: i64 = scalar(&conn, total_sql)?;
        let distinct: i64 = scalar(&conn, distinct_sql)?;
        let saved = total - distinct;
        println!(
            "  {col:<10} {:>9.1} MB total   {:>9.1} MB distinct   {:>8.1} MB repeated ({:.0}%)",
            mb(total as u64),
            mb(distinct as u64),
            mb(saved as u64),
            if total > 0 { 100.0 * saved as f64 / total as f64 } else { 0.0 }
        );
        report.push_str(&format!("{col} {total} {distinct}\n"));
    }

    // The same text in different session files is the same conversation
    // copied — that is where the repetition comes from.
    let cross = scalar(
        &conn,
        "SELECT count(*) FROM (SELECT text FROM block WHERE text IS NOT NULL GROUP BY text HAVING count(DISTINCT src_path) > 1)",
    )?;
    let any = scalar(
        &conn,
        "SELECT count(*) FROM (SELECT text FROM block WHERE text IS NOT NULL GROUP BY text HAVING count(*) > 1)",
    )?;
    println!(
        "  of the repeated texts, {cross} appear in more than one session file (of {any} that repeat at all)"
    );

    // ---- the writer's knobs ---------------------------------------------
    println!("\n== the writer's knobs (the whole table, every time)");
    let mut best: Option<(String, u64)> = None;
    for level in ["(default)", "3", "9", "19", "22"] {
        for rg in ["(default)", "4000000"] {
            let mut options = String::from("FORMAT PARQUET, COMPRESSION zstd");
            if level != "(default)" {
                options.push_str(&format!(", COMPRESSION_LEVEL {level}"));
            }
            if rg != "(default)" {
                options.push_str(&format!(", ROW_GROUP_SIZE {rg}"));
            }
            let path = out.join(format!(
                "knob_l{}_rg{}.parquet",
                level.replace('(', "").replace(')', ""),
                rg.replace('(', "").replace(')', "")
            ));
            let _ = fs::remove_file(&path);
            let t0 = Instant::now();
            let sql = format!(
                "COPY (SELECT * FROM block) TO '{}' ({options})",
                path.display()
            );
            if conn.execute_batch(&sql).is_err() {
                println!("  level {level:<10} rg {rg:<10} (not supported)");
                continue;
            }
            let size = fs::metadata(&path)?.len();
            let label = format!("level {level} rg {rg}");
            println!(
                "  {label:<28} {:>8.1} MB   {:.0}s",
                mb(size),
                t0.elapsed().as_secs_f64()
            );
            if best.as_ref().map(|(_, s)| size < *s).unwrap_or(true) {
                best = Some((label, size));
            }
        }
    }
    let (best_label, best_size) = best.clone().unwrap();
    println!("  best: {best_label} — {:.1} MB", mb(best_size));

    // ---- the layout that removes the repetition -------------------------
    // The texts go into their own table, addressed by a hash; the block
    // table keeps the address. Nothing is written twice.
    println!("\n== the layout: the texts in their own table, addressed by a hash");
    conn.execute_batch(
        "CREATE TABLE text_blob AS
         SELECT hash(text) AS text_id, text FROM block WHERE text IS NOT NULL GROUP BY text;
         CREATE TABLE block2 AS
         SELECT * EXCLUDE (text), hash(text) AS text_id FROM block;",
    )?;
    let blobs: i64 = scalar(&conn, "SELECT count(*) FROM text_blob")?;
    let blob_bytes: i64 = scalar(&conn, "SELECT sum(length(text)) FROM text_blob")?;
    println!("  texts     {blobs} distinct, {blob_bytes} bytes ({:.1} MB)", mb(blob_bytes as u64));

    for (label, table, options) in [
        ("texts", "text_blob", "FORMAT PARQUET, COMPRESSION zstd, COMPRESSION_LEVEL 19"),
        ("blocks", "block2", "FORMAT PARQUET, COMPRESSION zstd, COMPRESSION_LEVEL 19"),
    ] {
        let path = out.join(format!("layout_{label}.parquet"));
        let _ = fs::remove_file(&path);
        let sql = format!(
            "COPY (SELECT * FROM {table}) TO '{}' ({options})",
            path.display()
        );
        conn.execute_batch(&sql)?;
        println!("  {label:<9} {:>8.1} MB", mb(fs::metadata(&path)?.len()));
    }
    let layout_total = mb(fs::metadata(out.join("layout_texts.parquet"))?.len())
        + mb(fs::metadata(out.join("layout_blocks.parquet"))?.len());
    println!("  together  {layout_total:.1} MB");

    // The same texts, as a blob for xz to have.
    let ndjson = out.join("distinct_text.jsonl");
    let _ = fs::remove_file(&ndjson);
    conn.execute_batch(&format!(
        "COPY (SELECT text FROM text_blob) TO '{}' (FORMAT JSON, ARRAY false)",
        ndjson.display()
    ))?;
    println!(
        "  the distinct texts, as newline-delimited json: {:.1} MB ({} — give it to xz next)",
        mb(fs::metadata(&ndjson)?.len()),
        ndjson.display()
    );

    // ---- the per-column bill, at the best setting -----------------------
    let pq = out.join("knob_l19_rg4000000.parquet");
    if pq.exists() {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT path_in_schema, sum(total_compressed_size) AS bytes
             FROM parquet_metadata(?) GROUP BY 1 ORDER BY bytes DESC LIMIT 12",
        ) {
            let mut rows = stmt.query([pq.to_string_lossy().to_string()])?;
            println!("\n== the per-column bill (level 19, row group 4M)");
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                let bytes: i64 = row.get(1)?;
                println!("  {name:<14} {:>8.1} MB", mb(bytes.max(0) as u64));
            }
        }
    }

    Ok(())
}

fn scalar(conn: &Connection, sql: &str) -> Result<i64> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query([])?;
    match rows.next()? {
        Some(row) => Ok(row.get(0)?),
        None => Ok(0),
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
