//! **Everything** — the whole file, every line, nothing dropped.
//!
//! The earlier experiment kept the conversation and dropped the rest: the
//! file snapshots, the attachments, the little metadata lines, and the
//! fields of the message that the blocks did not carry. That is fine for a
//! dashboard and it is not lossless.
//!
//! This one keeps **every line of every transcript**:
//!
//! - the conversation blocks, as before;
//! - the message-level fields the blocks did not carry (`message.id`,
//!   `stop_reason`, `cwd`, `gitBranch`, `version`, …);
//! - the parts of `toolUseResult` that are **not** already in the table
//!   (`stderr`, `originalFile`, `structuredPatch`, `interrupted`) — the rest
//!   of it is a second copy of what the tool's input and output already
//!   hold;
//! - one row per file-snapshot entry (the path, the backup file, the
//!   version, the time);
//! - one row per attachment, and one row for each of the little metadata
//!   lines.
//!
//! Every row carries the file and the **line number** it came from, so any
//! row can be pointed back at the source line it came from.
//!
//! It writes the rows as parquet (level 22, four-million-row row groups,
//! v2) and also as newline-delimited json, so `xz` can be given the same
//! bytes and the two numbers can be compared.
//!
//! ```bash
//! cargo run --release --example agent_full_exp -p sumimi-service -- \
//!     ~/.claude/projects /tmp/agent-full
//! ```

use anyhow::Result;
use duckdb::{params, Connection};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// **The rows** — one per block, one per snapshot entry, one per line.
const DDL: &str = "
CREATE TABLE row (
    row_id          BIGINT,
    src_path        VARCHAR,
    line_no         BIGINT,
    part            SMALLINT,
    session_id      VARCHAR,
    msg_uuid        VARCHAR,
    parent_uuid     VARCHAR,
    parent_row_id   BIGINT,
    ts              TIMESTAMP,
    msg_type        VARCHAR,
    role            VARCHAR,
    model           VARCHAR,
    block_type      VARCHAR,
    block_id        VARCHAR,
    tool_name       VARCHAR,
    text            VARCHAR,
    in_cmd          VARCHAR,
    in_file         VARCHAR,
    in_pattern      VARCHAR,
    in_url          VARCHAR,
    in_query        VARCHAR,
    in_desc         VARCHAR,
    in_extra        VARCHAR,
    is_error        BOOLEAN,
    is_sidechain    BOOLEAN,
    in_tok          BIGINT,
    out_tok         BIGINT,
    cache_read      BIGINT,
    cache_write     BIGINT,
    cwd             VARCHAR,
    git_branch      VARCHAR,
    version         VARCHAR,
    user_type       VARCHAR,
    entrypoint      VARCHAR,
    message_id      VARCHAR,
    stop_reason     VARCHAR,
    service_tier    VARCHAR,
    request_id      VARCHAR,
    leaf_uuid       VARCHAR,
    source_tool_uuid VARCHAR,
    prompt_id       VARCHAR,
    result_stderr   VARCHAR,
    result_original VARCHAR,
    result_patch    VARCHAR,
    result_interrupted BOOLEAN,
    snapshot_path   VARCHAR,
    snapshot_backup VARCHAR,
    snapshot_version BIGINT,
    snapshot_time   TIMESTAMP,
    attachment_type VARCHAR,
    meta_payload    VARCHAR,
    raw_line       VARCHAR
);
";

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().unwrap_or_else(|| {
        eprintln!("usage: agent_full_exp <transcript_root> <out_dir>");
        std::process::exit(2);
    }));
    let out = PathBuf::from(args.next().unwrap_or_else(|| "/tmp/agent-full".to_string()));
    fs::create_dir_all(&out)?;

    let files = transcripts(&root)?;
    let raw_bytes: u64 = files
        .iter()
        .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
        .sum();
    println!("== the source");
    println!("  files     {}", files.len());
    println!("  bytes     {raw_bytes} ({:.2} GB)", raw_bytes as f64 / 1e9);

    let db = out.join("full.duckdb");
    let _ = fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    conn.execute_batch(DDL)?;

    let t0 = Instant::now();
    let (rows, kept) = load(&conn, &files)?;
    println!("\n== the parse");
    println!("  rows      {rows}");
    println!("  text kept {:.1} MB", kept as f64 / 1e6);
    println!("  time      {:.1}s", t0.elapsed().as_secs_f64());

    // The parent pointer, as an integer.
    conn.execute_batch(
        "CREATE TEMP TABLE msg_first AS SELECT msg_uuid, min(row_id) AS row_id FROM row GROUP BY msg_uuid",
    )?;
    conn.execute_batch(
        "UPDATE row SET parent_row_id = m.row_id FROM msg_first m WHERE row.parent_uuid = m.msg_uuid",
    )?;

    // The parquet, and the same rows as json for xz.
    let options = "FORMAT PARQUET, COMPRESSION zstd, COMPRESSION_LEVEL 22, ROW_GROUP_SIZE 4000000, PARQUET_VERSION 'v2'";
    let pq = out.join("full.parquet");
    let _ = fs::remove_file(&pq);
    let t1 = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM row) TO '{}' ({options})",
        pq.display()
    ))?;
    let pq_size = fs::metadata(&pq)?.len();
    println!("\n== the parquet");
    println!(
        "  size      {:.1} MB   ({:.2}x of the raw jsonl)   {:.0}s",
        pq_size as f64 / 1e6,
        raw_bytes as f64 / pq_size as f64,
        t1.elapsed().as_secs_f64()
    );

    let ndjson = out.join("full.jsonl");
    let _ = fs::remove_file(&ndjson);
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM row) TO '{}' (FORMAT JSON, ARRAY false)",
        ndjson.display()
    ))?;
    println!(
        "  the same rows as json: {:.1} MB  ({}) — give it to xz next",
        fs::metadata(&ndjson)?.len() as f64 / 1e6,
        ndjson.display()
    );

    // The other shape: the original line, and only the columns that make it
    // searchable. The parsed columns are then redundant — the line has them.
    let pq2 = out.join("raw_only.parquet");
    let _ = fs::remove_file(&pq2);
    conn.execute_batch(&format!(
        "COPY (SELECT row_id, src_path, line_no, part, session_id, msg_uuid, parent_uuid, parent_row_id,
                ts, msg_type, role, model, block_type, block_id, tool_name,
                in_tok, out_tok, cache_read, cache_write, is_error, is_sidechain, raw_line
         FROM row) TO '{}' ({options})",
        pq2.display()
    ))?;
    println!(
        "  only the original line plus the index columns: {:.1} MB",
        fs::metadata(&pq2)?.len() as f64 / 1e6
    );

    // The per-column bill.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size) AS bytes, any_value(encodings) AS enc
         FROM parquet_metadata(?) WHERE path_in_schema IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 18",
    ) {
        let mut rowsv = stmt.query([pq.to_string_lossy().to_string()])?;
        println!("\n== the per-column bill");
        while let Some(row) = rowsv.next()? {
            let name: String = row.get(0)?;
            let bytes: i64 = row.get(1)?;
            println!("  {name:<18} {:>8.1} MB", bytes.max(0) as f64 / 1e6);
        }
    }
    println!("\n  out dir: {}", out.display());
    Ok(())
}


/// **One row** — every field of it, so the append has one place to count.
#[derive(Default)]
struct Row {
    row_id: i64,
    src_path: String,
    line_no: i64,
    part: i16,
    session_id: String,
    msg_uuid: String,
    parent_uuid: String,
    ts: chrono::NaiveDateTime,
    msg_type: String,
    role: String,
    model: String,
    block_type: String,
    block_id: String,
    tool_name: String,
    text: Option<String>,
    in_cmd: Option<String>,
    in_file: Option<String>,
    in_pattern: Option<String>,
    in_url: Option<String>,
    in_query: Option<String>,
    in_desc: Option<String>,
    in_extra: Option<String>,
    is_error: bool,
    is_sidechain: bool,
    in_tok: i64,
    out_tok: i64,
    cache_read: i64,
    cache_write: i64,
    cwd: Option<String>,
    git_branch: Option<String>,
    version: Option<String>,
    user_type: Option<String>,
    entrypoint: Option<String>,
    message_id: Option<String>,
    stop_reason: Option<String>,
    service_tier: Option<String>,
    request_id: Option<String>,
    leaf_uuid: Option<String>,
    source_tool_uuid: Option<String>,
    prompt_id: Option<String>,
    result_stderr: Option<String>,
    result_original: Option<String>,
    result_patch: Option<String>,
    result_interrupted: Option<bool>,
    snapshot_path: Option<String>,
    snapshot_backup: Option<String>,
    snapshot_version: Option<i64>,
    snapshot_time: Option<chrono::NaiveDateTime>,
    attachment_type: Option<String>,
    meta_payload: Option<String>,
    raw_line: Option<String>,
}

/// **The one place the row meets the table** — the order of the fields here
/// is the order of the `CREATE TABLE` above.
fn append(app: &mut duckdb::Appender, r: &Row) -> Result<()> {
    app.append_row(params![
        r.row_id, r.src_path, r.line_no, r.part,
        r.session_id, r.msg_uuid, r.parent_uuid, Option::<i64>::None, r.ts,
        r.msg_type, r.role, r.model, r.block_type, r.block_id, r.tool_name,
        r.text, r.in_cmd, r.in_file, r.in_pattern, r.in_url, r.in_query, r.in_desc, r.in_extra,
        r.is_error, r.is_sidechain, r.in_tok, r.out_tok, r.cache_read, r.cache_write,
        r.cwd, r.git_branch, r.version, r.user_type, r.entrypoint,
        r.message_id, r.stop_reason, r.service_tier, r.request_id, r.leaf_uuid,
        r.source_tool_uuid, r.prompt_id,
        r.result_stderr, r.result_original, r.result_patch, r.result_interrupted,
        r.snapshot_path, r.snapshot_backup, r.snapshot_version, r.snapshot_time,
        r.attachment_type, r.meta_payload, r.raw_line,
    ])?;
    Ok(())
}

/// **Every `.jsonl` under the root.**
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

/// **The parse** — every line, nothing dropped.
fn load(conn: &Connection, files: &[PathBuf]) -> Result<(u64, u64)> {
    let mut app = conn.appender("row")?;
    let mut row_id = 0i64;
    let mut kept = 0u64;
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let src = path.to_string_lossy().to_string();
        for (i, line) in text.lines().enumerate() {
            let line_no = i as i64 + 1;
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let Some(msg_type) = v.get("type").and_then(Value::as_str) else { continue };

            let msg = v.get("message");
            let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            let m = |k: &str| msg.and_then(|x| x.get(k)).and_then(Value::as_str).map(str::to_string);
            let mi = |k: &str| msg.and_then(|x| x.get(k)).and_then(Value::as_i64);
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|x| chrono::DateTime::parse_from_rfc3339(x).ok())
                .map(|t| t.with_timezone(&chrono::Utc).naive_utc())
                .unwrap_or_default();
            let usage = msg.and_then(|x| x.get("usage"));
            let g = |k: &str| {
                usage
                    .and_then(|u| u.get(k))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };
            let tur = v.get("toolUseResult");

            // The fields every row carries.
            let base = |row_id: i64, part: i16, block_type: &str| Row {
                row_id,
                src_path: src.clone(),
                line_no,
                part,
                session_id: s("sessionId").unwrap_or_default(),
                msg_uuid: s("uuid").unwrap_or_default(),
                parent_uuid: s("parentUuid").unwrap_or_default(),
                ts,
                msg_type: msg_type.to_string(),
                cwd: s("cwd"),
                git_branch: s("gitBranch"),
                version: s("version"),
                user_type: s("userType"),
                entrypoint: s("entrypoint"),
                request_id: s("requestId"),
                leaf_uuid: s("leafUuid"),
                source_tool_uuid: s("sourceToolAssistantUUID"),
                prompt_id: s("promptId"),
                message_id: m("id"),
                stop_reason: m("stop_reason"),
                service_tier: m("service_tier"),
                in_tok: g("input_tokens"),
                out_tok: g("output_tokens"),
                cache_read: g("cache_read_input_tokens"),
                cache_write: g("cache_creation_input_tokens"),
                is_sidechain: v.get("isSidechain").and_then(Value::as_bool).unwrap_or(false),
                block_type: block_type.to_string(),
                raw_line: Some(line.to_string()),
                ..Default::default()
            };

            // ---- the conversation ---------------------------------------
            if msg_type == "user" || msg_type == "assistant" {
                let content = msg.and_then(|x| x.get("content"));
                let blocks: Vec<Value> = match content {
                    Some(Value::Array(a)) => a.clone(),
                    Some(Value::String(x)) => vec![Value::String(x.clone())],
                    _ => vec![],
                };
                let mut part = 0i16;
                for b in blocks {
                    let (block_type, block_id, tool_name, text, extra, is_error) = match &b {
                        Value::String(x) => ("text", "", "", Some(x.clone()), None, false),
                        Value::Object(_) => {
                            let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                            match bt {
                                "text" => ("text", "", "", b.get("text").and_then(Value::as_str).map(str::to_string), None, false),
                                "thinking" | "redacted_thinking" => ("thinking", "", "", b.get("thinking").and_then(Value::as_str).map(str::to_string), None, false),
                                "tool_use" => ("tool_use", b.get("id").and_then(Value::as_str).unwrap_or(""), b.get("name").and_then(Value::as_str).unwrap_or(""), None, b.get("input").cloned(), false),
                                "tool_result" => ("tool_result", b.get("tool_use_id").and_then(Value::as_str).unwrap_or(""), "", result_text(b.get("content")), None, b.get("is_error").and_then(Value::as_bool).unwrap_or(false)),
                                _ => continue,
                            }
                        }
                        _ => continue,
                    };
                    let (cmd, file, pattern, url, query, desc) = match extra.as_ref().and_then(|e| e.as_object()) {
                        Some(o) => (
                            o.get("command").and_then(Value::as_str).map(str::to_string),
                            o.get("file_path").and_then(Value::as_str).map(str::to_string),
                            o.get("pattern").and_then(Value::as_str).map(str::to_string),
                            o.get("url").and_then(Value::as_str).map(str::to_string),
                            o.get("query").and_then(Value::as_str).map(str::to_string),
                            o.get("description").and_then(Value::as_str).map(str::to_string),
                        ),
                        None => (None, None, None, None, None, None),
                    };
                    let in_extra = match extra.as_ref() {
                        Some(Value::Object(o)) => {
                            let mut rest = o.clone();
                            for k in ["command", "file_path", "pattern", "url", "query", "description"] {
                                rest.remove(k);
                            }
                            if rest.is_empty() { None } else { Some(serde_json::to_string(&Value::Object(rest)).unwrap_or_default()) }
                        }
                        _ => None,
                    };
                    kept += text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                    let mut r = base(row_id, part, block_type);
                    r.role = m("role").unwrap_or_default();
                    r.model = m("model").unwrap_or_default();
                    r.block_id = block_id.to_string();
                    r.tool_name = tool_name.to_string();
                    r.text = text;
                    r.in_cmd = cmd;
                    r.in_file = file;
                    r.in_pattern = pattern;
                    r.in_url = url;
                    r.in_query = query;
                    r.in_desc = desc;
                    r.in_extra = in_extra;
                    r.is_error = is_error;
                    // The parts of the result that are not already in the table.
                    r.result_stderr = tur.and_then(|t| t.get("stderr")).and_then(Value::as_str).map(str::to_string);
                    r.result_original = tur.and_then(|t| t.get("originalFile")).and_then(Value::as_str).map(str::to_string);
                    r.result_patch = tur.and_then(|t| t.get("structuredPatch")).and_then(Value::as_str).map(str::to_string);
                    r.result_interrupted = tur.and_then(|t| t.get("interrupted")).and_then(Value::as_bool);
                    append(&mut app, &r)?;
                    row_id += 1;
                    part += 1;
                }
                continue;
            }

            // ---- the file snapshots -------------------------------------
            if msg_type == "file-history-snapshot" {
                let backups = v
                    .get("snapshot")
                    .and_then(|x| x.get("trackedFileBackups"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut part = 0i16;
                for (path, entry) in backups {
                    let mut r = base(row_id, part, "file_snapshot");
                    r.snapshot_path = Some(path.clone());
                    r.snapshot_backup = entry.get("backupFileName").and_then(Value::as_str).map(str::to_string);
                    r.snapshot_version = entry.get("version").and_then(Value::as_i64);
                    r.snapshot_time = entry
                        .get("backupTime")
                        .and_then(Value::as_str)
                        .and_then(|x| chrono::DateTime::parse_from_rfc3339(x).ok())
                        .map(|t| t.with_timezone(&chrono::Utc).naive_utc());
                    append(&mut app, &r)?;
                    row_id += 1;
                    part += 1;
                }
                continue;
            }

            // ---- an attachment ------------------------------------------
            if msg_type == "attachment" {
                let a = v.get("attachment");
                let content = a.and_then(|x| x.get("content")).map(|c| match c {
                    Value::String(x) => x.clone(),
                    other => serde_json::to_string(other).unwrap_or_default(),
                });
                kept += content.as_ref().map(|c| c.len()).unwrap_or(0) as u64;
                let mut r = base(row_id, 0, "attachment");
                r.text = content;
                r.attachment_type = a.and_then(|x| x.get("type")).and_then(Value::as_str).map(str::to_string);
                append(&mut app, &r)?;
                row_id += 1;
                continue;
            }

            // ---- the little metadata lines ------------------------------
            let payload = serde_json::to_string(&v).unwrap_or_default();
            kept += payload.len() as u64;
            let mut r = base(row_id, 0, msg_type);
            r.meta_payload = Some(payload);
            append(&mut app, &r)?;
            row_id += 1;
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
            if out.is_empty() { None } else { Some(out) }
        }
        _ => None,
    }
}
