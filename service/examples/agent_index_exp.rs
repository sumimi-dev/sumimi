//! **The agent index, in the shape it should have** — one wide table, five
//! kinds of row, nothing dropped.
//!
//! The transcripts are JSONL: one line per message, and a message carries an
//! array of blocks. The index takes both apart and puts them in one table:
//!
//! - `kind = 'message'` — one row per message, carrying the message's own
//!   attributes (its uuid, its role, its model, its moment, **its tokens**);
//! - `kind = 'text'` / `'thinking'` — one row per block of prose;
//! - `kind = 'tool_call'` — one row per tool call, carrying **the call and
//!   its result together** (the input, the output, whether it failed, how
//!   long it took);
//! - `kind = 'meta'` — one row per metadata line (the title, the permission
//!   mode, the last prompt), its payload in the open column.
//!
//! **The tokens live on the message row only.** A message with three blocks
//! has one row carrying its usage, so `sum(out_tok)` counts it once — the
//! properties of a message repeat across its blocks, but a measure does not.
//!
//! **The result belongs to the call.** A tool's output is not the user's
//! words; it is the tool's answer, delivered in the user's turn. Folding it
//! into the call row keeps the turn that carried it honest (that turn said
//! nothing) and makes the questions column predicates: failed? how long?
//! what did it print?
//!
//! It also makes the table smaller: one row per call instead of two, so the
//! columns that repeat per row are paid half as often.
//!
//! ```bash
//! cargo run --release --example agent_index_exp -p sumimi-service -- \
//!     ~/.claude/projects /tmp/agent-exp
//! ```

use anyhow::Result;
use duckdb::{params, Connection};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DDL: &str = "
CREATE TABLE agent_event (
    -- **identity**
    session_id     VARCHAR,
    agent_id       VARCHAR,
    slug           VARCHAR,
    msg_uuid       VARCHAR,
    parent_msg_uuid VARCHAR,
    -- **what this row is**
    kind           VARCHAR,
    ord            SMALLINT,
    -- **the message's own attributes** (on the message row)
    msg_type       VARCHAR,
    role           VARCHAR,
    model          VARCHAR,
    ts             TIMESTAMP,
    in_tok         BIGINT,
    out_tok        BIGINT,
    cache_read     BIGINT,
    cache_write    BIGINT,
    cache_5m       BIGINT,
    cache_1h       BIGINT,
    thinking_tok   BIGINT,
    cwd            VARCHAR,
    git_branch     VARCHAR,
    -- **the block's own attributes**
    block_id       VARCHAR,
    tool_name      VARCHAR,
    t_text         VARCHAR,
    t_thinking     VARCHAR,
    t_result       VARCHAR,
    in_cmd         VARCHAR,
    cmd_prog       VARCHAR,
    cmd_args       VARCHAR,
    in_file        VARCHAR,
    in_pattern     VARCHAR,
    in_url         VARCHAR,
    in_query       VARCHAR,
    in_desc        VARCHAR,
    in_extra       VARCHAR,
    is_error       BOOLEAN,
    ts_result      TIMESTAMP,
    duration_ms    BIGINT,
    attrs          VARCHAR
);
";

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
    println!("  files     {}", files.len());
    println!("  bytes     {raw_bytes} ({:.2} GB)", raw_bytes as f64 / 1e9);

    // **Two passes**: the first collects the tool results (a result arrives
    // after the call that asked for it, so it cannot be written in the same
    // breath), the second writes the rows.
    let t0 = Instant::now();
    let results = collect_results(&files)?;
    println!("\n== the first pass");
    println!("  results   {}", results.len());
    println!("  time      {:.1}s", t0.elapsed().as_secs_f64());

    let db = out.join("agent.duckdb");
    let _ = fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    conn.execute_batch(DDL)?;

    let t1 = Instant::now();
    let (rows, text_bytes) = write_rows(&conn, &files, &results)?;
    println!("\n== the rows");
    println!("  rows      {rows}");
    println!("  text      {:.1} MB", text_bytes as f64 / 1e6);
    println!("  time      {:.1}s", t1.elapsed().as_secs_f64());

    // The parquet, and the same rows as json for xz.
    let options = "FORMAT PARQUET, COMPRESSION zstd, COMPRESSION_LEVEL 22, ROW_GROUP_SIZE 4000000, PARQUET_VERSION 'v2'";
    let pq = out.join("agent.parquet");
    let _ = fs::remove_file(&pq);
    let t2 = Instant::now();
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM agent_event) TO '{}' ({options})",
        pq.display()
    ))?;
    let pq_size = fs::metadata(&pq)?.len();
    println!("\n== the parquet");
    println!(
        "  size      {:.1} MB   ({:.2}x of the raw jsonl)   {:.0}s",
        pq_size as f64 / 1e6,
        raw_bytes as f64 / pq_size as f64,
        t2.elapsed().as_secs_f64()
    );

    println!("\n== the rows by kind");
    for (kind, n) in kinds(&conn)? {
        println!("  {kind:<12} {n}");
    }

    println!("\n== the per-column bill");
    if let Ok(mut stmt) = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size) AS bytes
         FROM parquet_metadata(?) WHERE path_in_schema IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 14",
    ) {
        let mut rows = stmt.query([pq.to_string_lossy().to_string()])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let bytes: i64 = row.get(1)?;
            println!("  {name:<18} {:>8.1} MB", bytes.max(0) as f64 / 1e6);
        }
    }

    // The questions the table is asked.
    println!("\n== the questions");
    for (label, sql) in questions() {
        let t = Instant::now();
        match conn.prepare(sql) {
            Ok(mut stmt) => {
                let n = stmt.column_count();
                let mut rows = stmt.query([])?;
                let mut first = String::new();
                if let Some(row) = rows.next()? {
                    for i in 0..n {
                        if i > 0 {
                            first.push_str(" | ");
                        }
                        let v: String = row.get(i).unwrap_or_default();
                        first.push_str(&v.chars().take(28).collect::<String>());
                    }
                }
                println!("  {label:<34} {:.3}s   {}", t.elapsed().as_secs_f64(), first);
            }
            Err(e) => println!("  {label:<34} FAILED: {e}"),
        }
    }
    println!("\n  out dir: {}", out.display());
    Ok(())
}

/// **A tool result, waiting for its call.**
type Result_ = (i64, Option<String>, bool);

/// **The first pass** — every tool result, keyed by the session and the
/// call's id.
fn collect_results(files: &[PathBuf]) -> Result<HashMap<(String, String), Vec<Result_>>> {
    let mut map: HashMap<(String, String), Vec<Result_>> = HashMap::new();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v.get("type").and_then(Value::as_str) != Some("user") {
                continue;
            }
            let session = v
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let session = session.as_str();
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.timestamp_millis())
                .unwrap_or(0);
            let content = v
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for b in content {
                if b.get("type").and_then(Value::as_str) != Some("tool_result") {
                    continue;
                }
                let id = b
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let text = result_text(b.get("content"));
                let is_error = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                map.entry((session.to_string(), id)).or_default().push((ts, text, is_error));
            }
        }
    }
    for list in map.values_mut() {
        list.sort_by_key(|(ts, _, _)| *ts);
    }
    Ok(map)
}

/// **The second pass** — every line, every block.
fn write_rows(
    conn: &Connection,
    files: &[PathBuf],
    results: &HashMap<(String, String), Vec<Result_>>,
) -> Result<(u64, u64)> {
    let mut app = conn.appender("agent_event")?;
    let mut rows = 0u64;
    let mut text_bytes = 0u64;
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let Some(line_type) = v.get("type").and_then(Value::as_str) else { continue };
            let session = v.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_string();
            let agent_id = v.get("agentId").and_then(Value::as_str).unwrap_or_default().to_string();
            let slug = v.get("slug").and_then(Value::as_str).unwrap_or_default().to_string();
            let msg_uuid = v.get("uuid").and_then(Value::as_str).unwrap_or_default().to_string();
            let parent_msg_uuid = v.get("parentUuid").and_then(Value::as_str).unwrap_or_default().to_string();
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.with_timezone(&chrono::Utc).naive_utc())
                .unwrap_or_default();
            let cwd = v.get("cwd").and_then(Value::as_str).map(str::to_string);
            let git_branch = v.get("gitBranch").and_then(Value::as_str).map(str::to_string);

            // ---- the metadata lines -------------------------------------
            if line_type != "user" && line_type != "assistant" {
                let attrs = serde_json::to_string(&v).unwrap_or_default();
                text_bytes += attrs.len() as u64;
                let r = Row {
                    session_id: session.clone(),
                    agent_id: agent_id.clone(),
                    slug: slug.clone(),
                    msg_uuid: msg_uuid.clone(),
                    parent_msg_uuid: parent_msg_uuid.clone(),
                    kind: "meta".to_string(),
                    msg_type: Some(line_type.to_string()),
                    attrs: Some(attrs),
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
                continue;
            }

            // ---- the message row ----------------------------------------
            let msg = v.get("message");
            let usage = msg.and_then(|m| m.get("usage"));
            let g = |k: &str| {
                usage
                    .and_then(|u| u.get(k))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };
            let cache_creation = usage.and_then(|u| u.get("cache_creation"));
            let thinking_tok = usage
                .and_then(|u| u.get("output_tokens_details"))
                .and_then(|d| d.get("thinking_tokens"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let r = Row {
                session_id: session.clone(),
                agent_id: agent_id.clone(),
                slug: slug.clone(),
                msg_uuid: msg_uuid.clone(),
                parent_msg_uuid: parent_msg_uuid.clone(),
                kind: "message".to_string(),
                msg_type: Some(line_type.to_string()),
                role: msg.and_then(|m| m.get("role")).and_then(Value::as_str).map(str::to_string),
                model: msg.and_then(|m| m.get("model")).and_then(Value::as_str).map(str::to_string),
                ts: Some(ts),
                in_tok: Some(g("input_tokens")),
                out_tok: Some(g("output_tokens")),
                cache_read: Some(g("cache_read_input_tokens")),
                cache_write: Some(g("cache_creation_input_tokens")),
                cache_5m: Some(
                    cache_creation
                        .and_then(|c| c.get("ephemeral_5m_input_tokens"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                ),
                cache_1h: Some(
                    cache_creation
                        .and_then(|c| c.get("ephemeral_1h_input_tokens"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                ),
                thinking_tok: Some(thinking_tok),
                cwd: cwd.clone(),
                git_branch: git_branch.clone(),
                ..Default::default()
            };
            append(&mut app, &r)?;
            rows += 1;

            // ---- the blocks --------------------------------------------
            let content = msg.and_then(|m| m.get("content"));
            let blocks: Vec<Value> = match content {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::String(x)) => vec![Value::String(x.clone())],
                _ => vec![],
            };
            for (ord, b) in blocks.iter().enumerate() {
                let ord = ord as i16;
                let (kind, block_id, tool_name, body, extra, is_error) = match b {
                    Value::String(x) => ("text", "", "", Some(x.clone()), None, false),
                    Value::Object(_) => {
                        let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                        match bt {
                            "text" => ("text", "", "", b.get("text").and_then(Value::as_str).map(str::to_string), None, false),
                            "thinking" | "redacted_thinking" => ("thinking", "", "", b.get("thinking").and_then(Value::as_str).map(str::to_string), None, false),
                            "tool_use" => ("tool_call", b.get("id").and_then(Value::as_str).unwrap_or(""), b.get("name").and_then(Value::as_str).unwrap_or(""), None, b.get("input").cloned(), false),
                            "tool_result" => continue,   // it belongs to the call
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
                let (cmd_prog, cmd_args) = match cmd.as_deref() {
                    Some(c) => {
                        let mut parts = c.splitn(2, char::is_whitespace);
                        let prog = parts.next().unwrap_or_default().to_string();
                        let args = parts.next().unwrap_or_default().trim().to_string();
                        (Some(prog), if args.is_empty() { None } else { Some(args) })
                    }
                    None => (None, None),
                };
                let (t_text, t_thinking) = if kind == "thinking" {
                    (None, body.clone())
                } else {
                    (body.clone(), None)
                };
                // The call's result: the first one that comes after the call.
                let (ts_result, t_result, err) = if kind == "tool_call" {
                    match results.get(&(session.clone(), block_id.to_string())) {
                        Some(list) => {
                            let call_ms = ts.and_utc().timestamp_millis();
                            let at = list.iter().find(|(rts, _, _)| *rts >= call_ms).or_else(|| list.first());
                            match at {
                                Some((rts, rtext, rerr)) => (
                                    chrono::DateTime::from_timestamp_millis(*rts)
                                        .map(|t| t.naive_utc()),
                                    rtext.clone(),
                                    *rerr,
                                ),
                                None => (None, None, false),
                            }
                        }
                        None => (None, None, false),
                    }
                } else {
                    (None, None, false)
                };
                let duration_ms = match ts_result {
                    Some(r) => (r.and_utc().timestamp_millis() - ts.and_utc().timestamp_millis()).max(0),
                    None => 0,
                };
                text_bytes += t_text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_thinking.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_result.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                let r = Row {
                    session_id: session.clone(),
                    agent_id: agent_id.clone(),
                    slug: slug.clone(),
                    msg_uuid: msg_uuid.clone(),
                    parent_msg_uuid: parent_msg_uuid.clone(),
                    kind: kind.to_string(),
                    ord,
                    msg_type: Some(line_type.to_string()),
                    block_id: Some(block_id.to_string()),
                    tool_name: Some(tool_name.to_string()),
                    t_text,
                    t_thinking,
                    t_result,
                    in_cmd: cmd,
                    cmd_prog,
                    cmd_args,
                    in_file: file,
                    in_pattern: pattern,
                    in_url: url,
                    in_query: query,
                    in_desc: desc,
                    in_extra,
                    is_error: Some(err),
                    ts_result,
                    duration_ms: Some(duration_ms),
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
            }
        }
    }
    app.flush()?;
    Ok((rows, text_bytes))
}

/// **One row** — every field of it, so the append has one place to count.
#[derive(Default)]
struct Row {
    session_id: String,
    agent_id: String,
    slug: String,
    msg_uuid: String,
    parent_msg_uuid: String,
    kind: String,
    ord: i16,
    msg_type: Option<String>,
    role: Option<String>,
    model: Option<String>,
    ts: Option<chrono::NaiveDateTime>,
    in_tok: Option<i64>,
    out_tok: Option<i64>,
    cache_read: Option<i64>,
    cache_write: Option<i64>,
    cache_5m: Option<i64>,
    cache_1h: Option<i64>,
    thinking_tok: Option<i64>,
    cwd: Option<String>,
    git_branch: Option<String>,
    block_id: Option<String>,
    tool_name: Option<String>,
    t_text: Option<String>,
    t_thinking: Option<String>,
    t_result: Option<String>,
    in_cmd: Option<String>,
    cmd_prog: Option<String>,
    cmd_args: Option<String>,
    in_file: Option<String>,
    in_pattern: Option<String>,
    in_url: Option<String>,
    in_query: Option<String>,
    in_desc: Option<String>,
    in_extra: Option<String>,
    is_error: Option<bool>,
    ts_result: Option<chrono::NaiveDateTime>,
    duration_ms: Option<i64>,
    attrs: Option<String>,
}

/// **The one place the row meets the table** — the order of the fields here
/// is the order of the `CREATE TABLE` above.
fn append(app: &mut duckdb::Appender, r: &Row) -> Result<()> {
    app.append_row(params![
        r.session_id, r.agent_id, r.slug, r.msg_uuid, r.parent_msg_uuid, r.kind, r.ord,
        r.msg_type, r.role, r.model, r.ts,
        r.in_tok, r.out_tok, r.cache_read, r.cache_write, r.cache_5m, r.cache_1h, r.thinking_tok,
        r.cwd, r.git_branch,
        r.block_id, r.tool_name, r.t_text, r.t_thinking, r.t_result, r.in_cmd, r.cmd_prog, r.cmd_args,
        r.in_file, r.in_pattern, r.in_url, r.in_query, r.in_desc, r.in_extra,
        r.is_error, r.ts_result, r.duration_ms, r.attrs,
    ])?;
    Ok(())
}

/// **The rows by kind.**
fn kinds(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare("SELECT kind, count(*) FROM agent_event GROUP BY 1 ORDER BY 2 DESC")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get(1)?));
    }
    Ok(out)
}

/// **The questions the table is asked.**
fn questions() -> Vec<(&'static str, &'static str)> {
    vec![
        ("the sessions, newest first", "SELECT slug, count(*) FROM agent_event WHERE kind='message' GROUP BY 1 ORDER BY 1 DESC LIMIT 1"),
        ("the cost of one session", "SELECT model, sum(out_tok), sum(cache_read) FROM agent_event WHERE kind='message' AND session_id=(SELECT session_id FROM agent_event WHERE kind='message' GROUP BY 1 ORDER BY count(*) DESC LIMIT 1) GROUP BY 1"),
        ("the calls that failed", "SELECT tool_name, count(*) FROM agent_event WHERE kind='tool_call' AND is_error GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("the slowest calls", "SELECT tool_name, duration_ms FROM agent_event WHERE kind='tool_call' ORDER BY duration_ms DESC LIMIT 1"),
        ("who touched a file", "SELECT tool_name, count(*) FROM agent_event WHERE in_file IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("a search through the text", "SELECT count(*) FROM agent_event WHERE t_text LIKE '%DuckDB%' OR t_thinking LIKE '%DuckDB%'"),
        ("the thinking, by session", "SELECT slug, sum(length(t_thinking)) FROM agent_event WHERE kind='thinking' GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("the sub-agents", "SELECT count(DISTINCT agent_id) FROM agent_event WHERE agent_id <> ''"),
    ]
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
