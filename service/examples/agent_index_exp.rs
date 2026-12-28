//! **The agent's transcripts, parsed into columns** — and how small the engine
//! can hold them.
//!
//! The question behind this experiment: the local transcripts of the coding
//! agents are the biggest thing on a machine that runs them. On the author's
//! machine, `~/.claude/projects` is **1.93 GB** of JSONL in 621 files, and
//! `xz -9` makes that **232 MB** (8.29x). Can the engine's own storage do
//! better? And what does a columnar layout buy besides the bytes — the
//! filtering and the search?
//!
//! **The rule this follows: if it can be a column, it is a column.** There is
//! no JSON blob in the table. The tool input is flattened into the keys that
//! actually occur (`command`, `file_path`, `pattern`, `url`, `query`,
//! `description`), and only the leftover keys stay as JSON — in their own
//! column, so the big columns stay big and searchable.
//!
//! **The rows are the blocks, not the messages.** One row per content block
//! (a text, a thinking, a tool use, a tool result). That is the granularity
//! filtering wants: "every tool use on this file" is a predicate on a column,
//! not a scan of a message's JSON.
//!
//! What it measures:
//!
//! - **the engine's own file** — the size on disk after a checkpoint, and the
//!   same size once `force_compression` is pinned to each codec in turn
//!   (each codec gets its own file, so a dropped table's free space cannot
//!   flatter the next measurement);
//! - **the parquet export** — the portable form the cold tier uses, with the
//!   per-column compressed sizes out of the parquet metadata;
//! - **the queries** — a filter, a time range, a substring search, and a
//!   search through an inverted index (built on a tenth of the rows, so its
//!   cost can be extrapolated).
//!
//! ```bash
//! cargo run --release --example agent_index_exp -p sumimi-service -- \
//!     ~/.claude/projects /tmp/agent-exp
//! ```

use anyhow::{Context, Result};
use duckdb::{params, Connection};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// **The rows** — one per content block.
const DDL: &str = "
CREATE TABLE block (
    row_id        BIGINT,
    src_path      VARCHAR,
    session_id    VARCHAR,
    msg_uuid      VARCHAR,
    parent_uuid   VARCHAR,
    ts            TIMESTAMP,
    msg_type      VARCHAR,
    role          VARCHAR,
    model         VARCHAR,
    block_type    VARCHAR,
    block_id      VARCHAR,
    tool_name     VARCHAR,
    text          VARCHAR,
    parent_row_id BIGINT,
    in_cmd        VARCHAR,
    in_file       VARCHAR,
    in_pattern    VARCHAR,
    in_url        VARCHAR,
    in_query      VARCHAR,
    in_desc       VARCHAR,
    in_extra      VARCHAR,
    is_error      BOOLEAN,
    is_sidechain  BOOLEAN,
    in_tok        BIGINT,
    out_tok       BIGINT,
    cache_read    BIGINT,
    cache_write   BIGINT
);
";

/// **The codecs to try on the engine's own storage** — DuckDB picks per column
/// by default; the question is what the best one costs.
const CODECS: &[&str] = &[
    "uncompressed",
    "constant",
    "rle",
    "dictionary",
    "bitpacking",
    "fsst",
    "alp",
    "zstd",
];

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().unwrap_or_else(|| {
        eprintln!("usage: agent_index_exp <transcript_root> <out_dir>");
        std::process::exit(2);
    }));
    let out = PathBuf::from(args.next().unwrap_or_else(|| "/tmp/agent-exp".to_string()));
    fs::create_dir_all(&out)?;

    let files = transcripts(&root)?;
    let raw_bytes: u64 = files
        .iter()
        .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
        .sum();
    println!("== the source");
    println!("  root      {}", root.display());
    println!("  files     {}", files.len());
    println!("  bytes     {raw_bytes} ({:.2} GB)", raw_bytes as f64 / 1e9);

    // ---- parse and load -------------------------------------------------
    let db = out.join("agent.duckdb");
    let _ = fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    conn.execute_batch(DDL)?;

    let t0 = Instant::now();
    let (rows, bytes_kept) = load(&conn, &files)?;
    let parse_s = t0.elapsed().as_secs_f64();
    println!("\n== the parse");
    println!("  rows      {rows}");
    println!(
        "  kept      {bytes_kept} bytes of text ({:.1} MB)",
        bytes_kept as f64 / 1e6
    );
    println!("  time      {parse_s:.1}s");

    // ---- the tree: the parent's uuid becomes the parent's row -----------
    // The uuid is 36 characters and the row id is an integer — and the
    // parent of a block is another block, so the reference can be the
    // number itself.
    conn.execute_batch(
        "CREATE TEMP TABLE msg_first AS SELECT msg_uuid, min(row_id) AS row_id FROM block GROUP BY msg_uuid",
    )?;
    conn.execute_batch(
        "UPDATE block SET parent_row_id = m.row_id FROM msg_first m WHERE block.parent_uuid = m.msg_uuid",
    )?;
    let linked = scalar_i64(
        &conn,
        "SELECT count(*) FROM block WHERE parent_row_id IS NOT NULL",
    )?;
    println!("  linked    {linked} blocks found their parent");

    // ---- the engine's own file -----------------------------------------
    conn.execute_batch("CHECKPOINT")?;
    let size_default = file_size(&db)?;
    println!("\n== the engine's own storage (agent.duckdb)");
    println!(
        "  default   {:.1} MB   ({:.2}x of the raw jsonl)",
        mb(size_default),
        raw_bytes as f64 / size_default as f64
    );

    // What the engine chose for each column.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT column_name, compression, count(*) AS segments
         FROM pragma_storage_info('block') GROUP BY column_name, compression ORDER BY column_name",
    ) {
        let mut rowsv = stmt.query([])?;
        let mut per: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
        while let Some(row) = rowsv.next()? {
            let name: String = row.get(0)?;
            let comp: String = row.get(1)?;
            let n: i64 = row.get(2)?;
            *per.entry(name).or_default().entry(comp).or_default() += n;
        }
        println!("\n== the codecs the engine picked, per column");
        for (name, codecs) in &per {
            let list: Vec<String> = codecs.iter().map(|(c, n)| format!("{c}x{n}")).collect();
            println!("  {name:<14} {}", list.join(" "));
        }
    }

    // ---- parquet (the portable form the cold tier uses) -----------------
    // Each row is a different question: which codec, which parquet version,
    // and what the file looks like once the ids are numbers instead of
    // strings — or once the text is put aside.
    println!("\n== parquet");
    let variants: Vec<(&str, String)> = vec![
        ("zstd", "SELECT * FROM block".to_string()),
        (
            "snappy",
            "SELECT * FROM block".to_string(),
        ),
        (
            "gzip",
            "SELECT * FROM block".to_string(),
        ),
        (
            "zstd v2",
            "SELECT * FROM block".to_string(),
        ),
        (
            "zstd v2, uuid ids",
            "SELECT * REPLACE (uuid(msg_uuid) AS msg_uuid) FROM block".to_string(),
        ),
        (
            "zstd v2, no parent uuid",
            "SELECT * EXCLUDE (parent_uuid) FROM block".to_string(),
        ),
        (
            "zstd v2, no text (the hot tier)",
            "SELECT * EXCLUDE (text) FROM block".to_string(),
        ),
        (
            "zstd v2, text only (the cold tier)",
            "SELECT row_id, text FROM block WHERE text IS NOT NULL".to_string(),
        ),
    ];
    for (label, select) in &variants {
        let codec = if label.contains("snappy") {
            "snappy"
        } else if label.contains("gzip") {
            "gzip"
        } else {
            "zstd"
        };
        let version = if label.contains("v2") { ", PARQUET_VERSION 'v2'" } else { "" };
        let path = out.join(format!("pq_{}.parquet", label.replace(' ', "_").replace(',', "")));
        let _ = fs::remove_file(&path);
        let sql = format!(
            "COPY ({select}) TO '{}' (FORMAT PARQUET, COMPRESSION {codec}{version})",
            path.display()
        );
        if conn.execute_batch(&sql).is_err() {
            println!("  {label:<32} (failed)");
            continue;
        }
        let size = file_size(&path)?;
        println!(
            "  {label:<32} {:>8.1} MB   ({:.2}x of the raw jsonl)",
            mb(size),
            raw_bytes as f64 / size.max(1) as f64
        );
    }
    // The one the rest of the report talks about.
    let _ = fs::rename(
        out.join("pq_zstd.parquet"),
        out.join("block_zstd.parquet"),
    )
    .or_else(|_| Ok::<(), std::io::Error>(()))?;

    // The per-column bill, out of the parquet metadata.
    let pq = out.join("block_zstd.parquet");
    if let Ok(mut stmt) = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size) AS bytes
         FROM parquet_metadata(?) GROUP BY 1 ORDER BY bytes DESC",
    ) {
        let mut rowsv = stmt.query([pq.to_string_lossy().to_string()])?;
        println!("\n== the per-column bill (parquet, zstd)");
        let mut total = 0u64;
        while let Some(row) = rowsv.next()? {
            let name: String = row.get(0)?;
            let bytes: i64 = row.get(1)?;
            total += bytes.max(0) as u64;
            println!("  {name:<14} {:>8.1} MB", mb(bytes.max(0) as u64));
        }
        println!("  {:<14} {:>8.1} MB", "TOTAL", mb(total));
    }

    // ---- one file per codec --------------------------------------------
    // Each codec gets its own database, so a dropped table's free space
    // cannot flatter the next measurement.
    println!("\n== force_compression, one codec at a time (its own file)");
    for codec in CODECS {
        let path = out.join(format!("codec_{codec}.duckdb"));
        let _ = fs::remove_file(&path);
        let c = Connection::open(&path)?;
        if !set_codec(&c, codec) {
            println!("  {codec:<14} (this engine does not have it)");
            continue;
        }
        let sql = format!(
            "CREATE TABLE block AS SELECT * FROM read_parquet('{}')",
            pq.display()
        );
        if c.execute_batch(&sql).is_err() {
            println!("  {codec:<14} (failed)");
            continue;
        }
        c.execute_batch("CHECKPOINT")?;
        let size = file_size(&path)?;
        println!(
            "  {codec:<14} {:>8.1} MB   ({:.2}x of the raw jsonl)",
            mb(size),
            raw_bytes as f64 / size.max(1) as f64
        );
    }

    // ---- the queries ----------------------------------------------------
    println!("\n== the queries (on the engine's own table)");
    timed(
        &conn,
        "filter: a tool name",
        "SELECT count(*) FROM block WHERE tool_name='Bash'",
    )?;
    timed(
        &conn,
        "filter: a file path",
        "SELECT count(*) FROM block WHERE in_file IS NOT NULL",
    )?;
    timed(
        &conn,
        "range:  a month",
        "SELECT count(*) FROM block WHERE ts >= '2026-12-01' AND ts < '2027-01-01'",
    )?;
    timed(
        &conn,
        "search: a substring",
        "SELECT count(*) FROM block WHERE text ILIKE '%error%'",
    )?;
    timed(
        &conn,
        "search: a substring (Chinese)",
        "SELECT count(*) FROM block WHERE text LIKE '%错误%'",
    )?;

    // ---- the inverted index ---------------------------------------------
    // Its own file, so its size is its own size and not the table's.
    println!("\n== the inverted index (its own file)");
    let index_db = out.join("index.duckdb");
    let _ = fs::remove_file(&index_db);
    let ic = Connection::open(&index_db)?;
    ic.execute_batch("CREATE TABLE term (term VARCHAR, row_id BIGINT)")?;
    let t0 = Instant::now();
    let mut app = ic.appender("term")?;
    let mut n_terms = 0u64;
    let mut stmt = conn.prepare("SELECT row_id, text FROM block")?;
    let mut rowsv = stmt.query([])?;
    while let Some(row) = rowsv.next()? {
        let row_id: i64 = row.get(0)?;
        let text: Option<String> = row.get(1)?;
        let Some(text) = text else { continue };
        for term in terms(&text) {
            app.append_row(params![term, row_id])?;
            n_terms += 1;
        }
    }
    app.flush()?;
    drop(app);
    ic.execute_batch("CHECKPOINT")?;
    let index_size = file_size(&index_db)?;
    println!("  terms      {n_terms}");
    println!("  time       {:.1}s", t0.elapsed().as_secs_f64());
    println!(
        "  size       {:.1} MB (the data itself is {:.1} MB as parquet)",
        mb(index_size),
        mb(file_size(&pq)?)
    );
    // The index is attached, so the search is a join over both.
    ic.execute_batch(&format!(
        "ATTACH '{}' AS data (READ_ONLY)",
        out.join("agent.duckdb").display()
    ))?;
    timed(
        &ic,
        "search: through the index",
        "SELECT count(*) FROM data.block b JOIN main.term t ON t.row_id=b.row_id WHERE t.term='error'",
    )?;
    timed(
        &ic,
        "search: through the index (Chinese)",
        "SELECT count(*) FROM data.block b JOIN main.term t ON t.row_id=b.row_id WHERE t.term='错误'",
    )?;
    timed(
        &ic,
        "search: through the index (a rare term)",
        "SELECT count(*) FROM data.block b JOIN main.term t ON t.row_id=b.row_id WHERE t.term='kubernetes'",
    )?;

    println!("\n  out dir: {}", out.display());
    Ok(())
}

/// **Pin the storage codec** — the setting is spelled in lower case here, and
/// the engine's own spelling is tried too.
fn set_codec(conn: &Connection, codec: &str) -> bool {
    for spelling in [codec.to_string(), codec.to_uppercase()] {
        if conn
            .execute_batch(&format!("SET force_compression='{spelling}'"))
            .is_ok()
        {
            return true;
        }
    }
    false
}

/// **Every `.jsonl` under the root** — the sessions and the sub-agents.
fn transcripts(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// **The parse** — one row per content block, and the text we keep.
fn load(conn: &Connection, files: &[PathBuf]) -> Result<(u64, u64)> {
    let mut app = conn.appender("block")?;
    let mut row_id = 0i64;
    let mut kept = 0u64;
    for path in files {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let src = path.to_string_lossy().to_string();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(msg_type) = v.get("type").and_then(Value::as_str) else {
                continue;
            };
            if msg_type != "user" && msg_type != "assistant" {
                continue;
            }
            let msg = v.get("message");
            let role = msg
                .and_then(|m| m.get("role"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let model = msg
                .and_then(|m| m.get("model"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let session_id = v.get("sessionId").and_then(Value::as_str).unwrap_or("");
            let msg_uuid = v.get("uuid").and_then(Value::as_str).unwrap_or("");
            let parent_uuid = v.get("parentUuid").and_then(Value::as_str).unwrap_or("");
            let is_sidechain = v.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.with_timezone(&chrono::Utc).naive_utc())
                .unwrap_or_default();
            let usage = msg.and_then(|m| m.get("usage"));
            let g = |k: &str| {
                usage
                    .and_then(|u| u.get(k))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };

            let content = msg.and_then(|m| m.get("content"));
            let blocks: Vec<Value> = match content {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::String(s)) => vec![Value::String(s.clone())],
                _ => vec![],
            };
            for b in blocks {
                let (block_type, block_id, tool_name, text, extra, is_error) = match &b {
                    Value::String(s) => ("text", "", "", Some(s.clone()), None, false),
                    Value::Object(_) => {
                        let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                        match bt {
                            "text" => (
                                "text",
                                "",
                                "",
                                b.get("text").and_then(Value::as_str).map(str::to_string),
                                None,
                                false,
                            ),
                            // **The thinking's own key is `thinking`**, not `text` —
                            // and it is a quarter of the assistant's bytes.
                            "thinking" | "redacted_thinking" => (
                                "thinking",
                                "",
                                "",
                                b.get("thinking").and_then(Value::as_str).map(str::to_string),
                                None,
                                false,
                            ),
                            "tool_use" => (
                                "tool_use",
                                b.get("id").and_then(Value::as_str).unwrap_or(""),
                                b.get("name").and_then(Value::as_str).unwrap_or(""),
                                None,
                                b.get("input").cloned(),
                                false,
                            ),
                            "tool_result" => (
                                "tool_result",
                                b.get("tool_use_id").and_then(Value::as_str).unwrap_or(""),
                                "",
                                result_text(b.get("content")),
                                None,
                                b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                            ),
                            _ => continue,
                        }
                    }
                    _ => continue,
                };
                // The tool input, flattened into the columns that occur.
                let (cmd, file, pattern, url, query, desc) = match extra.as_ref().and_then(|e| e.as_object())
                {
                    Some(o) => (
                        o.get("command").and_then(Value::as_str),
                        o.get("file_path").and_then(Value::as_str),
                        o.get("pattern").and_then(Value::as_str),
                        o.get("url").and_then(Value::as_str),
                        o.get("query").and_then(Value::as_str),
                        o.get("description").and_then(Value::as_str),
                    ),
                    None => (None, None, None, None, None, None),
                };
                let in_extra = match extra.as_ref() {
                    Some(Value::Object(o)) => {
                        let mut rest = o.clone();
                        for k in [
                            "command",
                            "file_path",
                            "pattern",
                            "url",
                            "query",
                            "description",
                        ] {
                            rest.remove(k);
                        }
                        if rest.is_empty() {
                            None
                        } else {
                            Some(serde_json::to_string(&Value::Object(rest)).unwrap_or_default())
                        }
                    }
                    _ => None,
                };
                kept += text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                app.append_row(params![
                    row_id,
                    src.clone(),
                    session_id,
                    msg_uuid,
                    parent_uuid,
                    ts,
                    msg_type,
                    role,
                    model,
                    block_type,
                    block_id,
                    tool_name,
                    text,
                    Option::<i64>::None,
                    cmd,
                    file,
                    pattern,
                    url,
                    query,
                    desc,
                    in_extra,
                    is_error,
                    is_sidechain,
                    g("input_tokens"),
                    g("output_tokens"),
                    g("cache_read_input_tokens"),
                    g("cache_creation_input_tokens"),
                ])?;
                row_id += 1;
            }
        }
    }
    app.flush()?;
    Ok((row_id as u64, kept))
}

/// **A tool result's content** — a string, or the text of the blocks.
fn result_text(content: Option<&Value>) -> Option<String> {
    match content? {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let mut out = String::new();
            for b in a {
                if let Some(t) = b.get("text").and_then(Value::as_str) {
                    out.push_str(t);
                }
            }
            if out.is_empty() {
                None
            } else {
                Some(out)
            }
        }
        _ => None,
    }
}

/// **The terms of a text** — the words, and the CJK characters on their own
/// plus the bigrams between them (there are no spaces in Chinese, so a
/// two-character word is a term only if the pair is indexed).
fn terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut prev_cjk: Option<char> = None;
    for ch in text.chars() {
        if ch.is_alphanumeric() && ch.is_ascii() {
            word.push(ch.to_ascii_lowercase());
            continue;
        }
        if word.len() >= 3 && seen.insert(word.clone()) {
            out.push(std::mem::take(&mut word));
        } else {
            word.clear();
        }
        if is_cjk(ch) {
            let t = ch.to_string();
            if seen.insert(t.clone()) {
                out.push(t);
            }
            if let Some(p) = prev_cjk {
                let bigram = format!("{p}{ch}");
                if seen.insert(bigram.clone()) {
                    out.push(bigram);
                }
            }
            prev_cjk = Some(ch);
        } else {
            prev_cjk = None;
        }
    }
    if word.len() >= 3 && seen.insert(word.clone()) {
        out.push(word);
    }
    out
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
    )
}

fn timed(conn: &Connection, label: &str, sql: &str) -> Result<()> {
    let t0 = Instant::now();
    let n = scalar_i64(conn, sql)?;
    println!(
        "  {label:<34} {:>10} rows   {:.3}s",
        n,
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}

fn scalar_i64(conn: &Connection, sql: &str) -> Result<i64> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query([])?;
    match rows.next()? {
        Some(row) => Ok(row.get(0)?),
        None => Ok(0),
    }
}

fn file_size(path: &Path) -> Result<u64> {
    Ok(fs::metadata(path)
        .with_context(|| format!("{}", path.display()))?
        .len())
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
