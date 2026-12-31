//! **The agent index, in the shape it should have** — one wide table, six
//! kinds of row, nothing dropped.
//!
//! The transcripts are JSONL: one line per message, and a message carries an
//! array of blocks. The index takes both apart and puts them in one table:
//!
//! - `kind = 'message'` — one row per message, carrying the message's own
//!   attributes (its id, its role, its model, its moment, **its tokens**);
//! - `kind = 'text'` / `'thinking'` — one row per block of prose;
//! - `kind = 'tool_call'` — one row per tool call, carrying **the call and
//!   its result together** (the input, the output, whether it failed, how
//!   long it took);
//! - `kind = 'compaction'` — one row per compaction boundary;
//! - `kind = 'meta'` — one row per metadata line (the title, the permission
//!   mode, the last prompt), its payload in the open column.
//!
//! **The tokens live on the message row only.** A message with three blocks
//! has one row carrying its usage, so `sum(usage_output_tokens)` counts it
//! once — the properties of a message repeat across its blocks, but a
//! measure does not.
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
//! **The table is the agents' table, not one agent's.** Every row says which
//! agent wrote it (`producer`), which build (`producer_version`), and which
//! model provider was behind the model (`provider`). The identity columns
//! hold what the source called a thing (`src_id`, `src_parent_id`) — the
//! four agents do not agree on what an id is, and the table does not invent
//! one they would have to be translated into.
//!
//! **The three agents, one table.** The source is an argument:
//! `claude` reads a projects directory, `pi` a sessions directory,
//! `opencode` a SQLite store, and `all` reads all three on this machine
//! into one table.
//!
//! ```bash
//! cargo run --release --example agent_index_exp -p sumimi-service -- \
//!     all ~/.claude/projects /tmp/agent-all
//! ```

use anyhow::Result;
use duckdb::{params, Connection};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// **Which agent wrote the rows** — the table is the agents' table, and every
/// row says which one it came from.
const PRODUCER: &str = "claude_code";

const DDL: &str = "
CREATE TABLE agent_event (
    -- **who wrote this row** — which agent, which build of it, which provider
    -- served the model. The table is the agents' table, not one agent's.
    producer         VARCHAR,
    producer_version VARCHAR,
    provider         VARCHAR,
    -- **identity**
    session_id     VARCHAR,
    agent_id       VARCHAR,
    slug           VARCHAR,
    src_id         VARCHAR,
    src_parent_id  VARCHAR,
    parent_session_id VARCHAR,
    parent_call_id VARCHAR,
    -- **what this row is**
    kind           VARCHAR,
    -- **the row's class** — the kind, refined into one vocabulary the four
    -- producers share: prompt / message / text / thinking / tool /
    -- compaction / meta.
    type           VARCHAR,
    -- **how it ended** — five states and no more: ok / failed /
    -- blocked_by_user / interrupted.
    status         VARCHAR,
    ord            SMALLINT,
    -- **the turn this row belongs to** — the last user input before it.
    -- A turn is a unit the producers themselves use (Claude Code's
    -- `interaction`, Codex's turn), so it is a unit we can share.
    turn_id        VARCHAR,
    -- **the prompt this row answers** — the transcript's own `promptId`.
    -- It is the one id the producers also publish (`prompt.id`).
    prompt_id      VARCHAR,
    -- **the message's own attributes** (on the message row)
    msg_type       VARCHAR,
    role           VARCHAR,
    model          VARCHAR,
    ts             TIMESTAMP,
    usage_input_tokens  BIGINT,
    usage_output_tokens BIGINT,
    usage_cache_read_input_tokens  BIGINT,
    usage_cache_write_input_tokens BIGINT,
    usage_reasoning_output_tokens BIGINT,
    cache_5m       BIGINT,
    cache_1h       BIGINT,
    cwd            VARCHAR,
    git_branch     VARCHAR,
    is_sidechain     BOOLEAN,
    user_type        VARCHAR,
    entrypoint       VARCHAR,
    request_id       VARCHAR,
    response_id      VARCHAR,
    service_tier     VARCHAR,
    stop_reason      VARCHAR,
    is_api_error     BOOLEAN,
    permission_mode  VARCHAR,
    -- **the block's own attributes**
    call_id        VARCHAR,
    tool_name      VARCHAR,
    -- **the payload — one column.** What was said, what was thought, what
    -- was asked, what came back: four segments, always four, so the column
    -- stays one kind of thing. (Measured: a column whose shape varies with
    -- the row's kind compresses worse than four fixed columns, because the
    -- compressor sees less of itself.)
    body           VARCHAR,
    t_thinking_sig VARCHAR,
    in_cmd         VARCHAR,
    cmd_prog       VARCHAR,
    in_file        VARCHAR,
    in_pattern     VARCHAR,
    in_url         VARCHAR,
    in_query       VARCHAR,
    in_desc        VARCHAR,
    ts_result      TIMESTAMP,
    duration_ms    BIGINT,
    result_stderr    VARCHAR,
    result_original  VARCHAR,
    result_patch     VARCHAR,
    result_interrupted BOOLEAN,
    attrs          VARCHAR
);

-- **The session's own facts** -- the title it was given, the permission
-- mode it ran under, the prompt that was last typed into it, the skills
-- that were attached to it. These are facts about a *session*, not about
-- a step in one, so they do not belong in the event table.
CREATE TABLE agent_session_fact (
    producer         VARCHAR,
    producer_version VARCHAR,
    session_id       VARCHAR,
    agent_id         VARCHAR,
    slug             VARCHAR,
    -- **what kind of fact** -- title / permission_mode / last_prompt /
    -- attachment / queue_operation / agent_name / pr_link / ...
    fact             VARCHAR,
    ts               TIMESTAMP,
    value            VARCHAR
);

-- **The files the agent touched, and what they looked like afterwards.**
-- The transcript carries the pointer (the backup's name, its time, the
-- version); the content lives in the agent's own backup store.
CREATE TABLE agent_file_version (
    producer         VARCHAR,
    session_id       VARCHAR,
    -- **the path, as it was recorded** -- relative, because that is what
    -- the file snapshot says
    file_path        VARCHAR,
    version          INTEGER,
    backup_file_name VARCHAR,
    ts               TIMESTAMP
);
";

/// **The separator between the payload's segments** — a control character,
/// so it cannot occur in the text it separates.
const SEGMENT: char = '\u{1f}';

/// **The row's payload — one column, four segments, always four.**
///
/// The segments are: what was said, what was thought, what was asked, what
/// came back. The count never changes, so the column is one kind of thing.
fn body_of(
    text: Option<&str>,
    thinking: Option<&str>,
    extra: Option<&str>,
    result: Option<&str>,
) -> String {
    format!(
        "{}{}{}{}{}{}{}",
        text.unwrap_or(""),
        SEGMENT,
        thinking.unwrap_or(""),
        SEGMENT,
        extra.unwrap_or(""),
        SEGMENT,
        result.unwrap_or("")
    )
}

/// **What this row is** — the kind, refined into one vocabulary.
fn type_of(kind: &str, role: Option<&str>) -> String {
    match kind {
        "message" => match role {
            Some("user") => "prompt",
            _ => "message",
        },
        "text" => "text",
        "thinking" => "thinking",
        "tool_call" => "tool",
        "compaction" => "compaction",
        _ => "meta",
    }
    .to_string()
}

/// **How it ended** — five states and no more.
///
/// The two that matter are the ones a boolean cannot tell apart: a call
/// the user refused is not a call that failed.
fn status_of(is_error: bool, interrupted: bool, result: Option<&str>) -> String {
    if let Some(r) = result {
        if r.starts_with("The user doesn't want to proceed") || r.contains("requires approval") {
            return "blocked_by_user".to_string();
        }
    }
    if interrupted {
        return "interrupted".to_string();
    }
    if is_error {
        return "failed".to_string();
    }
    "ok".to_string()
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source = args.next().unwrap_or_else(|| {
        eprintln!("usage: agent_index_exp <claude|pi|opencode> <path> <out_dir>");
        std::process::exit(2);
    });
    let root = PathBuf::from(args.next().unwrap_or_else(|| {
        eprintln!("usage: agent_index_exp <claude|pi|opencode> <path> <out_dir>");
        std::process::exit(2);
    }));
    let out = PathBuf::from(args.next().unwrap_or_else(|| "/tmp/agent-exp".to_string()));
    fs::create_dir_all(&out)?;

    let db = out.join("agent.duckdb");
    let _ = fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    conn.execute_batch(DDL)?;

    let t1 = Instant::now();
    let (rows, text_bytes, raw_bytes) = match source.as_str() {
        "claude" => {
            let files = transcripts(&root)?;
            let raw_bytes: u64 = files
                .iter()
                .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
                .sum();
            println!("== the source");
            println!("  producer  claude_code");
            println!("  files     {}", files.len());
            println!("  bytes     {raw_bytes} ({:.2} GB)", raw_bytes as f64 / 1e9);

            // **Two passes**: the first collects the tool results (a result
            // arrives after the call that asked for it, so it cannot be
            // written in the same breath), the second writes the rows.
            let t0 = Instant::now();
            let (results, launches, starts) = collect_results(&files)?;
            // **Which call launched which sub-agent** — the prompt is the
            // join: the parent's call carries it, and the sub-agent's first
            // line is it.
            let mut launched: HashMap<(String, String), String> = HashMap::new();
            for ((session, agent_id), (prompt, ts, _)) in &starts {
                let mut best: Option<(i64, String)> = None;
                for (s2, ts2, key) in &launches {
                    if s2 != session || ts2 > ts {
                        continue;
                    }
                    let (p2, id2) = key.split_once('\u{1}').unwrap_or((key.as_str(), ""));
                    // **The sub-agent's first line is the prompt with a
                    // preamble in front of it** — so the prompt is *inside*
                    // it, not equal to it.
                    if p2.is_empty() || !prompt.contains(p2) {
                        continue;
                    }
                    if best.as_ref().map(|(bt, _)| *ts2 >= *bt).unwrap_or(true) {
                        best = Some((*ts2, id2.to_string()));
                    }
                }
                if let Some((_, id)) = best {
                    launched.insert((session.clone(), agent_id.clone()), id);
                }
            }
            println!("  launches  {} sub-agents matched to a call", launched.len());
            println!("\n== the first pass");
            println!("  results   {}", results.len());
            println!("  time      {:.1}s", t0.elapsed().as_secs_f64());
            let (r, t) = write_rows(&conn, &files, &results, &launched)?;
            (r, t, raw_bytes)
        }
        "all" => {
            // **The three of them, in one table** — the point of the shape.
            let files = transcripts(&root)?;
            let raw_bytes: u64 = files
                .iter()
                .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
                .sum();
            println!("== the source");
            println!("  producers claude_code, pi, opencode, codex");
            let t0 = Instant::now();
            let (results, launches, starts) = collect_results(&files)?;
            let mut launched: HashMap<(String, String), String> = HashMap::new();
            for ((session, agent_id), (prompt, ts, _)) in &starts {
                let mut best: Option<(i64, String)> = None;
                for (s2, ts2, key) in &launches {
                    if s2 != session || ts2 > ts {
                        continue;
                    }
                    let (p2, id2) = key.split_once('\u{1}').unwrap_or((key.as_str(), ""));
                    if p2.is_empty() || !prompt.contains(p2) {
                        continue;
                    }
                    if best.as_ref().map(|(bt, _)| *ts2 >= *bt).unwrap_or(true) {
                        best = Some((*ts2, id2.to_string()));
                    }
                }
                if let Some((_, id)) = best {
                    launched.insert((session.clone(), agent_id.clone()), id);
                }
            }
            println!("  launches  {} sub-agents matched to a call", launched.len());
            println!("\n== the first pass");
            println!("  results   {}", results.len());
            println!("  time      {:.1}s", t0.elapsed().as_secs_f64());
            let (r1, t1) = write_rows(&conn, &files, &results, &launched)?;
            // **The other two, from where they live on this machine.**
            let home = std::env::var("HOME").unwrap_or_default();
            let pi_root = PathBuf::from(&home).join(".pi/agent/sessions");
            let pi_files = transcripts(&pi_root)?;
            let (r2, t2) = write_pi(&conn, &pi_files)?;
            let oc_db = PathBuf::from(&home).join(".local/share/opencode/opencode.db");
            let (r3, t3) = write_opencode(&conn, &oc_db)?;
            let codex_root = PathBuf::from(&home).join(".codex/sessions");
            let codex_files = transcripts(&codex_root)?;
            let (r4, t4) = write_codex(&conn, &codex_files)?;
            // **A bench keeps each run's storage in its own directory**, so
            // the bench's runs are read too — the same directories the
            // collector's own roots point at.
            let mut r5 = 0;
            let mut t5 = 0;
            let bench = PathBuf::from("/tmp/bench/runs");
            if bench.exists() {
                let mut pi_roots: Vec<String> = Vec::new();
                let mut oc_roots: Vec<String> = Vec::new();
                let mut cx_roots: Vec<String> = Vec::new();
                for agent in ["pi", "opencode", "codex"] {
                    let dir = bench.join(agent);
                    let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                    for e in entries.flatten() {
                        let w = e.path();
                        match agent {
                            "pi" => pi_roots.push(w.join("pi").to_string_lossy().to_string()),
                            "opencode" => {
                                let db = w.join("data/opencode/opencode.db");
                                if db.exists() {
                                    oc_roots.push(db.to_string_lossy().to_string());
                                }
                            }
                            _ => cx_roots.push(w.join("codex/sessions").to_string_lossy().to_string()),
                        }
                    }
                }
                if !pi_roots.is_empty() {
                    let files: Vec<PathBuf> = pi_roots.iter().flat_map(|r| transcripts(Path::new(r)).unwrap_or_default()).collect();
                    let (a, b) = write_pi(&conn, &files)?;
                    r5 += a;
                    t5 += b;
                }
                if !oc_roots.is_empty() {
                    for r in &oc_roots {
                        let (a, b) = write_opencode(&conn, Path::new(r))?;
                        r5 += a;
                        t5 += b;
                    }
                }
                if !cx_roots.is_empty() {
                    let files: Vec<PathBuf> = cx_roots.iter().flat_map(|r| transcripts(Path::new(r)).unwrap_or_default()).collect();
                    let (a, b) = write_codex(&conn, &files)?;
                    r5 += a;
                    t5 += b;
                }
            }
            (r1 + r2 + r3 + r4 + r5, t1 + t2 + t3 + t4 + t5, raw_bytes)
        }
        "codex" => {
            // **Several roots** — a batch keeps each run's storage in its
            // own directory, and the collector reads all of them.
            let mut files = Vec::new();
            for part in root.to_string_lossy().split(',') {
                let p = PathBuf::from(part);
                if p.is_dir() {
                    files.extend(transcripts(&p)?);
                } else if p.exists() {
                    files.push(p);
                }
            }
            let raw_bytes: u64 = files
                .iter()
                .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
                .sum();
            println!("== the source");
            println!("  producer  codex");
            println!("  files     {}", files.len());
            println!("  bytes     {raw_bytes} ({:.2} MB)", raw_bytes as f64 / 1e6);
            let (r, t) = write_codex(&conn, &files)?;
            (r, t, raw_bytes)
        }
        "pi" => {
            let mut files = Vec::new();
            for part in root.to_string_lossy().split(',') {
                files.extend(transcripts(&PathBuf::from(part))?);
            }
            let raw_bytes: u64 = files
                .iter()
                .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
                .sum();
            println!("== the source");
            println!("  producer  pi");
            println!("  files     {}", files.len());
            println!("  bytes     {raw_bytes} ({:.2} MB)", raw_bytes as f64 / 1e6);
            let (r, t) = write_pi(&conn, &files)?;
            (r, t, raw_bytes)
        }
        "opencode" => {
            println!("== the source");
            println!("  producer  opencode");
            let mut rows = 0u64;
            let mut text_bytes = 0u64;
            let mut raw_bytes = 0u64;
            for part in root.to_string_lossy().split(',') {
                let p = PathBuf::from(part);
                // **A root is a database file, or a directory that holds one.**
                let db = if p.is_dir() {
                    let mut found = None;
                    for cand in ["opencode.db", "data/opencode/opencode.db"] {
                        let c = p.join(cand);
                        if c.exists() {
                            found = Some(c);
                            break;
                        }
                    }
                    match found {
                        Some(c) => c,
                        None => continue,
                    }
                } else {
                    p
                };
                let size = fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
                println!("  db        {}  ({:.2} MB)", db.display(), size as f64 / 1e6);
                raw_bytes += size;
                let (r, t) = write_opencode(&conn, &db)?;
                rows += r;
                text_bytes += t;
            }
            (rows, text_bytes, raw_bytes)
        }
        other => {
            eprintln!("unknown source: {other}");
            std::process::exit(2);
        }
    };
    println!("\n== the rows");
    println!("  events    {rows}");
    if let Ok(mut stmt) = conn.prepare(
        "SELECT (SELECT count(*) FROM agent_session_fact),
                (SELECT count(*) FROM agent_file_version)",
    ) {
        if let Some(row) = stmt.query([])?.next()? {
            let facts: i64 = row.get(0)?;
            let versions: i64 = row.get(1)?;
            println!("  session   {facts} facts   {versions} file versions");
        }
    }
    println!("  text      {:.1} MB", text_bytes as f64 / 1e6);
    println!("  time      {:.1}s", t1.elapsed().as_secs_f64());

    // The parquet, and the same rows as json for xz.
    let options = "FORMAT PARQUET, COMPRESSION zstd, COMPRESSION_LEVEL 22, ROW_GROUP_SIZE 4000000, PARQUET_VERSION 'v2'";
    let t2 = Instant::now();
    // **Three tables, three files.** The events, the session's own facts,
    // and the files it touched — each on its own, because a Parquet file
    // holds one table.
    let mut total = 0u64;
    for (table, file) in [
        ("agent_event", "agent.parquet"),
        ("agent_session_fact", "agent_session_fact.parquet"),
        ("agent_file_version", "agent_file_version.parquet"),
    ] {
        let pq = out.join(file);
        let _ = fs::remove_file(&pq);
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM {table}) TO '{}' ({options})",
            pq.display()
        ))?;
        let size = fs::metadata(&pq)?.len();
        total += size;
        println!("  {table:<20} {:.1} MB", size as f64 / 1e6);
    }
    let pq_size = total;
    println!("\n== the parquet");
    println!(
        "  size      {:.1} MB   ({:.2}x of the raw)   {:.0}s",
        pq_size as f64 / 1e6,
        raw_bytes as f64 / pq_size as f64,
        t2.elapsed().as_secs_f64()
    );

    println!("\n== the rows by kind");
    for (kind, n) in kinds(&conn)? {
        println!("  {kind:<12} {n}");
    }

    println!("\n== the rows by producer");
    for (p, n) in producers(&conn)? {
        println!("  {p:<12} {n}");
    }

    println!("\n== the per-column bill");
    if let Ok(mut stmt) = conn.prepare(
        "SELECT path_in_schema, sum(total_compressed_size) AS bytes
         FROM parquet_metadata(?) WHERE path_in_schema IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 14",
    ) {
        let mut rows = stmt.query([out.join("agent.parquet").to_string_lossy().to_string()])?;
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
type Result_ = (i64, Option<String>, bool, Option<String>, Option<String>, Option<String>, Option<bool>);

/// **An agent call, and the prompt it was given.**
type Launch = (String, i64, String);

/// **The usage of one thing** — the four counters and the time.
type Usage = (i64, i64, i64, i64, i64);

/// **The five arguments of a tool call** — the command, the pattern, the
/// url, the description and the file.
type ToolArgs = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// **The three facts of a session** — its parent, its directory and its
/// version.
type SessionMeta = (Option<String>, Option<String>, Option<String>);

/// **What the first pass collects** — the tool results by the session and
/// the call's id, the agent calls with their prompts, and the sub-agents with
/// the prompts they started with.
type Collected = (
    HashMap<(String, String), Vec<Result_>>,
    Vec<Launch>,
    HashMap<(String, String), Launch>,
);

/// **The first pass** — every tool result, keyed by the session and the
/// call's id; every agent call, with the prompt it was given; every
/// sub-agent, with the prompt it started with.
fn collect_results(files: &[PathBuf]) -> Result<Collected> {
    let mut map: HashMap<(String, String), Vec<Result_>> = HashMap::new();
    let mut launches: Vec<Launch> = Vec::new();
    let mut starts: HashMap<(String, String), Launch> = HashMap::new();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let line_type = v.get("type").and_then(Value::as_str).unwrap_or_default();
            let session = v
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let agent_id = v.get("agentId").and_then(Value::as_str).unwrap_or_default().to_string();
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.timestamp_millis())
                .unwrap_or(0);
            let content = v.get("message").and_then(|m| m.get("content"));

            if line_type == "user" {
                // The tool results, keyed by the call they answer.
                if let Some(blocks) = content.and_then(Value::as_array) {
                    for b in blocks {
                        if !matches!(
                            b.get("type").and_then(Value::as_str),
                            Some("tool_result") | Some("mcp_tool_result")
                        ) {
                            continue;
                        }
                        let id = b
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let text = result_text(b.get("content"));
                        let is_error = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                        // **The parts of the result that are not a copy of
                        // what the table already holds.**
                        let tur = v.get("toolUseResult");
                        let stderr =
                            tur.and_then(|t| t.get("stderr")).and_then(Value::as_str).map(str::to_string);
                        let original =
                            tur.and_then(|t| t.get("originalFile")).and_then(Value::as_str).map(str::to_string);
                        // **It is a list of hunks, not a string** — reading it
                        // as a string dropped all 14,000 of them.
                        let patch = tur
                            .and_then(|t| t.get("structuredPatch"))
                            .filter(|v| !v.is_null())
                            .map(|v| serde_json::to_string(v).unwrap_or_default());
                        let interrupted = tur.and_then(|t| t.get("interrupted")).and_then(Value::as_bool);
                        map.entry((session.clone(), id)).or_default().push((
                            ts,
                            text,
                            is_error,
                            stderr,
                            original,
                            patch,
                            interrupted,
                        ));
                    }
                }
                // **A sub-agent's first line** — the prompt it was given,
                // with a preamble in front of it. It is the other half of
                // the join with the call that launched it.
                if !agent_id.is_empty() {
                    if let Some(prompt) = content.and_then(Value::as_str) {
                        starts.entry((session.clone(), agent_id.clone())).or_insert((
                            prompt.to_string(),
                            ts,
                            agent_id.clone(),
                        ));
                    }
                }
            }

            if line_type == "assistant" {
                // **The calls that launched a sub-agent.**
                if let Some(blocks) = content.and_then(Value::as_array) {
                    for b in blocks {
                        if b.get("type").and_then(Value::as_str) != Some("tool_use")
                            || !matches!(
                                b.get("name").and_then(Value::as_str),
                                Some("Agent") | Some("Task")
                            )
                        {
                            continue;
                        }
                        let prompt = b
                            .get("input")
                            .and_then(|i| i.get("prompt"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let id = b.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                        launches.push((session.clone(), ts, format!("{prompt}\u{1}{id}")));
                    }
                }
            }
        }
    }
    for list in map.values_mut() {
        list.sort_by_key(|(ts, ..)| *ts);
    }
    Ok((map, launches, starts))
}

/// **The second pass** — every line, every block.
fn write_rows(
    conn: &Connection,
    files: &[PathBuf],
    results: &HashMap<(String, String), Vec<Result_>>,
    launched: &HashMap<(String, String), String>,
) -> Result<(u64, u64)> {
    let mut app = conn.appender("agent_event")?;
    let mut app_session = conn.appender("agent_session_fact")?;
    let mut app_version = conn.appender("agent_file_version")?;
    let mut rows = 0u64;
    let mut text_bytes = 0u64;
    // **Claude Code copies the parent's lines into every sub-agent's file.**
    // The same message therefore arrives once per sub-agent — on this
    // machine, one message was copied eight times, and its tokens were
    // counted eight times. A message is one row: the first copy wins
    // (the parent's own file is read first), and the copies are skipped.
    let mut seen: HashSet<(String, String)> = HashSet::new();
    // **The turn each session is in** — the last user input before it.
    let mut turn_anchor: HashMap<String, String> = HashMap::new();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let Some(line_type) = v.get("type").and_then(Value::as_str) else { continue };
            let uuid = v.get("uuid").and_then(Value::as_str).unwrap_or_default();
            if !uuid.is_empty() {
                let session = v
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !seen.insert((session.to_string(), uuid.to_string())) {
                    continue;
                }
            }
            let session = v.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_string();
            let agent_id = v.get("agentId").and_then(Value::as_str).unwrap_or_default().to_string();
            let slug = v.get("slug").and_then(Value::as_str).unwrap_or_default().to_string();
            let src_id = v.get("uuid").and_then(Value::as_str).unwrap_or_default().to_string();
            let src_parent_id = v.get("parentUuid").and_then(Value::as_str).unwrap_or_default().to_string();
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
                let kind = match v.get("subtype").and_then(Value::as_str) {
                    Some("compact_boundary") => "compaction",
                    _ => "meta",
                };
                if kind == "meta" {
                    // **A line about the session is a session's own fact; a
                    // line about a file's backup is a file's version.**
                    // Neither is a step in the work, so neither is an event.
                    let _ = route_meta(
                        &mut app_session,
                        &mut app_version,
                        PRODUCER,
                        v.get("version").and_then(Value::as_str).map(str::to_string),
                        &session,
                        &agent_id,
                        &slug,
                        line_type,
                        Some(ts),
                        &attrs,
                    )?;
                    if rows % 1_000 == 0 {
                        app.flush()?;
                    }
                    continue;
                }
                let r = Row {
                    producer: PRODUCER.to_string(),
                    producer_version: v.get("version").and_then(Value::as_str).map(str::to_string),
                    session_id: session.clone(),
                    agent_id: agent_id.clone(),
                    slug: slug.clone(),
                    src_id: src_id.clone(),
                    src_parent_id: src_parent_id.clone(),
                    parent_call_id: launched.get(&(session.clone(), agent_id.clone())).cloned(),
                    kind: kind.to_string(),
                    turn_id: turn_anchor.get(&session).cloned(),
                    msg_type: Some(line_type.to_string()),
                    is_sidechain: v.get("isSidechain").and_then(Value::as_bool),
                    user_type: v.get("userType").and_then(Value::as_str).map(str::to_string),
                    entrypoint: v.get("entrypoint").and_then(Value::as_str).map(str::to_string),
                    request_id: v.get("requestId").and_then(Value::as_str).map(str::to_string),
                    permission_mode: v.get("permissionMode").and_then(Value::as_str).map(str::to_string),
                    attrs: Some(attrs),
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
                if rows % 1_000 == 0 {
                    app.flush()?;
                }
                continue;
            }

            // ---- the message row ----------------------------------------
            // **A line that only carries a tool's answer is not a message.**
            // Claude Code hands the result back as a user line; the result
            // itself is already on the call row. Keeping both would keep the
            // same fact twice — 128,927 rows of nothing but ids and a
            // timestamp.
            if line_type == "user" && carries_tool_result(&v) {
                continue;
            }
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
            let role = msg.and_then(|m| m.get("role")).and_then(Value::as_str).map(str::to_string);
            // **A turn starts at a user input.** The producers count their
            // turns the same way — Claude Code's `interaction` span, Codex's
            // turn — and we measured both boundaries against the transcripts
            // and they agree.
            if role.as_deref() == Some("user") {
                turn_anchor.insert(session.clone(), src_id.clone());
            }
            let r = Row {
                producer: PRODUCER.to_string(),
                producer_version: v.get("version").and_then(Value::as_str).map(str::to_string),
                session_id: session.clone(),
                agent_id: agent_id.clone(),
                slug: slug.clone(),
                src_id: src_id.clone(),
                src_parent_id: src_parent_id.clone(),
                parent_call_id: launched.get(&(session.clone(), agent_id.clone())).cloned(),
                kind: "message".to_string(),
                turn_id: turn_anchor.get(&session).cloned(),
                prompt_id: v.get("promptId").and_then(Value::as_str).map(str::to_string),
                msg_type: Some(line_type.to_string()),
                is_sidechain: v.get("isSidechain").and_then(Value::as_bool),
                user_type: v.get("userType").and_then(Value::as_str).map(str::to_string),
                entrypoint: v.get("entrypoint").and_then(Value::as_str).map(str::to_string),
                request_id: v.get("requestId").and_then(Value::as_str).map(str::to_string),
                permission_mode: v.get("permissionMode").and_then(Value::as_str).map(str::to_string),
                response_id: msg.and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string),
                // **The usage object carries it on nearly every assistant
                // message; the message object only on some of them.**
                service_tier: msg
                    .and_then(|m| m.get("service_tier"))
                    .or_else(|| usage.and_then(|u| u.get("service_tier")))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                stop_reason: msg.and_then(|m| m.get("stop_reason")).and_then(Value::as_str).map(str::to_string),
                is_api_error: v.get("isApiErrorMessage").and_then(Value::as_bool),
                role,
                model: msg.and_then(|m| m.get("model")).and_then(Value::as_str).map(str::to_string),
                ts: Some(ts),
                usage_input_tokens: Some(g("input_tokens")),
                usage_output_tokens: Some(g("output_tokens")),
                usage_cache_read_input_tokens: Some(g("cache_read_input_tokens")),
                usage_cache_write_input_tokens: Some(g("cache_creation_input_tokens")),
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
                usage_reasoning_output_tokens: Some(thinking_tok),
                cwd: cwd.clone(),
                git_branch: git_branch.clone(),
                // **The transcript does not name the provider.** Deriving
                // it from the model name is a guess (the model may be
                // served by a gateway), so it stays null here; the price
                // lookup uses the model's canonical provider entry.
                provider: None,
                attrs: rest_of_line(&v, msg),
                ..Default::default()
            };
            append(&mut app, &r)?;
            rows += 1;
            if rows % 1_000 == 0 {
                app.flush()?;
            }

            // ---- the blocks --------------------------------------------
            let content = msg.and_then(|m| m.get("content"));
            let blocks: Vec<Value> = match content {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::String(x)) => vec![Value::String(x.clone())],
                _ => vec![],
            };
            for (ord, b) in blocks.iter().enumerate() {
                let ord = ord as i16;
                let (kind, block_id, tool_name, body, extra, _is_error) = match b {
                    Value::String(x) => ("text", "", "", Some(x.clone()), None, false),
                    Value::Object(_) => {
                        let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                        match bt {
                            "text" => ("text", "", "", b.get("text").and_then(Value::as_str).map(str::to_string), None, false),
                            "thinking" | "redacted_thinking" => ("thinking", "", "", b.get("thinking").and_then(Value::as_str).map(str::to_string), None, false),
                            "tool_use" | "mcp_tool_use" => {
                                // **The mcp call is a call.** It carries the same
                                // shape as a tool call, plus the server it went to.
                                let mut input = b.get("input").cloned().unwrap_or(Value::Null);
                                if let Some(sn) = b.get("server_name").and_then(Value::as_str) {
                                    if let Some(o) = input.as_object_mut() {
                                        o.insert("server_name".to_string(), Value::String(sn.to_string()));
                                    }
                                }
                                (
                                    "tool_call",
                                    b.get("id").and_then(Value::as_str).unwrap_or(""),
                                    b.get("name").and_then(Value::as_str).unwrap_or(""),
                                    None,
                                    Some(input),
                                    false,
                                )
                            }
                            "tool_result" | "mcp_tool_result" => continue,   // it belongs to the call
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
                // **The program's name** — the head of the command line.
                // The arguments are not a column of their own: they are
                // already inside `in_cmd`, and a second copy cost eight
                // megabytes for nothing.
                let cmd_prog = cmd
                    .as_deref()
                    .map(|c| c.split_whitespace().next().unwrap_or_default().to_string());
                let (t_text, t_thinking) = if kind == "thinking" {
                    (None, body.clone())
                } else {
                    (body.clone(), None)
                };
                // **The thinking's signature** — the encrypted blob the model
                // asks to be sent back verbatim. It is not readable, but it is
                // a fact about the block, and dropping it would be the one
                // place the table loses something it could have kept.
                let t_thinking_sig = if kind == "thinking" {
                    b.get("signature").and_then(Value::as_str).map(str::to_string)
                } else {
                    None
                };
                // The call's result: the first one that comes after the call.
                let (ts_result, t_result, err, stderr, original, patch, interrupted) = if kind == "tool_call" {
                    match results.get(&(session.clone(), block_id.to_string())) {
                        Some(list) => {
                            let call_ms = ts.and_utc().timestamp_millis();
                            let at = list.iter().find(|(rts, ..)| *rts >= call_ms).or_else(|| list.first());
                            match at {
                                Some((rts, rtext, rerr, rerr_stderr, roriginal, rpatch, rinterrupted)) => (
                                    chrono::DateTime::from_timestamp_millis(*rts).map(|t| t.naive_utc()),
                                    rtext.clone(),
                                    *rerr,
                                    rerr_stderr.clone(),
                                    roriginal.clone(),
                                    rpatch.clone(),
                                    *rinterrupted,
                                ),
                                None => (None, None, false, None, None, None, None),
                            }
                        }
                        None => (None, None, false, None, None, None, None),
                    }
                } else {
                    (None, None, false, None, None, None, None)
                };
                let duration_ms = match ts_result {
                    Some(r) => (r.and_utc().timestamp_millis() - ts.and_utc().timestamp_millis()).max(0),
                    None => 0,
                };
                text_bytes += t_text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_thinking.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_result.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                let r = Row {
                    producer: PRODUCER.to_string(),
                    producer_version: v.get("version").and_then(Value::as_str).map(str::to_string),
                    session_id: session.clone(),
                    agent_id: agent_id.clone(),
                    slug: slug.clone(),
                    src_id: src_id.clone(),
                    src_parent_id: src_parent_id.clone(),
                    parent_call_id: launched.get(&(session.clone(), agent_id.clone())).cloned(),
                    kind: kind.to_string(),
                    turn_id: turn_anchor.get(&session).cloned(),
                    ord,
                    msg_type: Some(line_type.to_string()),
                    call_id: Some(block_id.to_string()),
                    tool_name: Some(tool_name.to_string()),
                    t_text,
                    t_thinking,
                    t_thinking_sig,
                    t_result,
                    in_cmd: cmd,
                    cmd_prog,
                    in_file: file,
                    in_pattern: pattern,
                    in_url: url,
                    in_query: query,
                    in_desc: desc,
                    in_extra,
                    is_error: Some(err),
                    // **The block carries the message's moment.** Claude
                    // Code timestamps the line, not the block inside it, so
                    // without this every call, text and thinking row had a
                    // null ts — and a null ts means "no order", which
                    // quietly breaks every question about *when*.
                    ts: Some(ts),
                    ts_result,
                    duration_ms: Some(duration_ms),
                    result_stderr: stderr,
                    result_original: original,
                    result_patch: patch,
                    result_interrupted: interrupted,
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
                if rows % 1_000 == 0 {
                    app.flush()?;
                }
            }
        }
    }
    app.flush()?;
    Ok((rows, text_bytes))
}

/// **Codex's rollouts** — JSONL, one object per line, each with a `type`
/// and a `payload`.
///
/// Four rules, all read off real rollouts:
///
/// 1. **The content comes from `response_item`, the tokens from
///    `token_usage_record`** — the `event_msg` stream repeats the same
///    items, so taking the words from both would store every sentence
///    twice.
/// 2. **The assistant message's id *is* the response id**, and the token
///    record carries that id ⇒ the usage attaches to the message row with
///    no guessing at all.
/// 3. **There is no tree.** The items have ids but no parent; the order is
///    the order of the file.
/// 4. **The call and its result are two items** joined by `call_id`.
fn write_codex(conn: &Connection, files: &[PathBuf]) -> Result<(u64, u64)> {
    let mut app = conn.appender("agent_event")?;
    // **The turn is the source's own.** Codex writes a `turn_context`
    // record for every turn, and that record carries the turn's id — the
    // same id the producer publishes as the turn in its own telemetry.
    let mut turn_anchor: Option<String> = None;
    let mut app_session = conn.appender("agent_session_fact")?;
    let mut app_version = conn.appender("agent_file_version")?;
    let mut rows = 0u64;
    let mut text_bytes = 0u64;

    // **The first pass** — the results and the usage.
    let mut results: HashMap<(String, String), Result_> = HashMap::new();
    let mut usage: HashMap<(String, String), Usage> = HashMap::new();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let mut session = String::new();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let t = v.get("type").and_then(Value::as_str).unwrap_or("");
            let p = v.get("payload").unwrap_or(&Value::Null);
            if t == "session_meta" {
                session = p
                    .get("id")
                    .or_else(|| p.get("session_id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                continue;
            }
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(ts_of)
                .unwrap_or(0);
            if t == "response_item" {
                let pt = p.get("type").and_then(Value::as_str).unwrap_or("");
                if pt == "function_call_output" {
                    let call_id =
                        p.get("call_id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let out = p.get("output").and_then(Value::as_str).map(str::to_string);
                    // **Codex does not say whether the call failed** — the
                    // shell's exit code is in the text.
                    let failed = out
                        .as_deref()
                        .and_then(|o| {
                            o.split("Process exited with code ")
                                .nth(1)
                                .and_then(|r| r.split_whitespace().next())
                                .and_then(|c| c.parse::<i64>().ok())
                        })
                        .map(|code| code != 0)
                        .unwrap_or(false);
                    results.insert(
                        (session.clone(), call_id),
                        (ts, out, failed, None, None, None, None),
                    );
                }
            }
            if t == "token_usage_record" {
                let response_id = p
                    .get("response_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let u = p.get("usage");
                let g = |k: &str| u.and_then(|u| u.get(k)).and_then(Value::as_i64).unwrap_or(0);
                usage.insert(
                    (session.clone(), response_id),
                    (
                        g("input_tokens"),
                        g("output_tokens"),
                        g("cached_input_tokens"),
                        g("cache_write_input_tokens"),
                        g("reasoning_output_tokens"),
                    ),
                );
            }
        }
    }

    // **The second pass** — every line.
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let mut session = String::new();
        let mut cwd: Option<String> = None;
        let mut producer_version: Option<String> = None;
        let mut provider: Option<String> = None;
        let mut model: Option<String> = None;
        // **The response ids that already have a message row** — a turn that
        // only called tools has none, and its tokens need a row of their own.
        let mut turns_seen: HashSet<String> = HashSet::new();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let t = v.get("type").and_then(Value::as_str).unwrap_or("").to_string();
            let p = v.get("payload").unwrap_or(&Value::Null);
            let ts = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(ts_of)
                .map(|t| {
                    chrono::DateTime::from_timestamp_millis(t)
                        .map(|d| d.naive_utc())
                        .unwrap_or_default()
                });

            match t.as_str() {
                "session_meta" => {
                    session = p
                        .get("id")
                        .or_else(|| p.get("session_id"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    cwd = p.get("cwd").and_then(Value::as_str).map(str::to_string);
                    producer_version =
                        p.get("cli_version").and_then(Value::as_str).map(str::to_string);
                    provider = p.get("model_provider").and_then(Value::as_str).map(str::to_string);
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "codex",
                        producer_version.clone(),
                        &session, "", "",
                        "session_meta",
                        ts,
                        &serde_json::to_string(p).unwrap_or_default(),
                    )?;
                }
                "turn_context" => {
                    // **The turn's own id lives here** — and so does the
                    // model, which the messages do not carry.
                    if let Some(t) = p.get("turn_id").and_then(Value::as_str) {
                        turn_anchor = Some(t.to_string());
                    }
                    if let Some(m) = p.get("model").and_then(Value::as_str) {
                        model = Some(m.to_string());
                    }
                    if let Some(c) = p.get("cwd").and_then(Value::as_str) {
                        cwd = Some(c.to_string());
                    }
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "codex",
                        producer_version.clone(),
                        &session, "", "",
                        "turn_context",
                        ts,
                        &serde_json::to_string(p).unwrap_or_default(),
                    )?;
                }
                "response_item" => {
                    let pt = p.get("type").and_then(Value::as_str).unwrap_or("").to_string();
                    match pt.as_str() {
                        "message" => {
                            let src_id =
                                p.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                            let role = p.get("role").and_then(Value::as_str).unwrap_or("").to_string();
                            if role == "assistant" {
                                let head = src_id.split('_').next().unwrap_or("").to_string();
                                if !head.is_empty() {
                                    turns_seen.insert(head);
                                }
                            }
                            // **The message's id is the response id with a
                            // suffix** (`<response_id>_msg_1`), so the usage
                            // is found by the part before the first `_`.
                            let u = usage
                                .get(&(session.clone(), src_id.clone()))
                                .or_else(|| {
                                    let head = src_id.split('_').next().unwrap_or("");
                                    usage.get(&(session.clone(), head.to_string()))
                                })
                                .copied();
                            let r = Row {
                                producer: "codex".to_string(),
                                producer_version: producer_version.clone(),
                                provider: provider.clone(),
                                session_id: session.clone(),
                                src_id: src_id.clone(),
                                kind: "message".to_string(),
                        turn_id: turn_anchor.clone(),
                                msg_type: Some("message".to_string()),
                                role: Some(role.clone()),
                                model: model.clone(),
                                response_id: Some(src_id.clone()),
                                ts,
                                usage_input_tokens: u.map(|x| x.0),
                                usage_output_tokens: u.map(|x| x.1),
                                usage_cache_read_input_tokens: u.map(|x| x.2),
                                usage_cache_write_input_tokens: u.map(|x| x.3),
                                usage_reasoning_output_tokens: u.map(|x| x.4),
                                cwd: cwd.clone(),
                                ..Default::default()
                            };
                            append(&mut app, &r)?;
                            rows += 1;
                            // **The words** — one row per content item.
                            let items: Vec<Value> = match p.get("content") {
                                Some(Value::Array(a)) => a.clone(),
                                Some(Value::String(x)) => vec![Value::String(x.clone())],
                                _ => vec![],
                            };
                            for (ord, b) in items.iter().enumerate() {
                                let text = match b {
                                    Value::String(x) => Some(x.clone()),
                                    Value::Object(_) => {
                                        b.get("text").and_then(Value::as_str).map(str::to_string)
                                    }
                                    _ => None,
                                };
                                let Some(text) = text else { continue };
                                text_bytes += text.len() as u64;
                                let r = Row {
                                    producer: "codex".to_string(),
                                    producer_version: producer_version.clone(),
                                    provider: provider.clone(),
                                    session_id: session.clone(),
                                    src_id: src_id.clone(),
                                    kind: "text".to_string(),
                        turn_id: turn_anchor.clone(),
                                    ord: ord as i16,
                                    msg_type: Some("message".to_string()),
                                    role: Some(role.clone()),
                                    t_text: Some(text),
                                    model: model.clone(),
                                    ts,
                                    cwd: cwd.clone(),
                                    ..Default::default()
                                };
                                append(&mut app, &r)?;
                                rows += 1;
                            }
                        }
                        "reasoning" => {
                            let src_id =
                                p.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                            let items: Vec<Value> = match p.get("content") {
                                Some(Value::Array(a)) => a.clone(),
                                _ => vec![],
                            };
                            for (ord, b) in items.iter().enumerate() {
                                let Some(text) = b.get("text").and_then(Value::as_str) else {
                                    continue;
                                };
                                text_bytes += text.len() as u64;
                                let r = Row {
                                    producer: "codex".to_string(),
                                    producer_version: producer_version.clone(),
                                    provider: provider.clone(),
                                    session_id: session.clone(),
                                    src_id: src_id.clone(),
                                    kind: "thinking".to_string(),
                        turn_id: turn_anchor.clone(),
                                    ord: ord as i16,
                                    msg_type: Some("reasoning".to_string()),
                                    t_thinking: Some(text.to_string()),
                                    model: model.clone(),
                                    ts,
                                    cwd: cwd.clone(),
                                    ..Default::default()
                                };
                                append(&mut app, &r)?;
                                rows += 1;
                            }
                        }
                        "function_call" => {
                            let call_id =
                                p.get("call_id").and_then(Value::as_str).unwrap_or_default().to_string();
                            let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                            // **The arguments are a JSON string.**
                            let args = p
                                .get("arguments")
                                .and_then(Value::as_str)
                                .and_then(|a| serde_json::from_str::<Value>(a).ok());
                            let (cmd, file, pattern, url, desc) = codex_args(args.as_ref());
                            let in_extra = codex_extra(args.as_ref());
                            let cmd_prog = split_command(cmd.as_deref());
                            let (ts_result, t_result, err) =
                                match results.get(&(session.clone(), call_id.clone())) {
                                    Some((rts, rtext, rerr, ..)) => (
                                        chrono::DateTime::from_timestamp_millis(*rts)
                                            .map(|x| x.naive_utc()),
                                        rtext.clone(),
                                        *rerr,
                                    ),
                                    None => (None, None, false),
                                };
                            text_bytes += t_result.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                            let r = Row {
                                producer: "codex".to_string(),
                                producer_version: producer_version.clone(),
                                provider: provider.clone(),
                                session_id: session.clone(),
                                kind: "tool_call".to_string(),
                        turn_id: turn_anchor.clone(),
                                msg_type: Some("function_call".to_string()),
                                call_id: Some(call_id.clone()),
                                tool_name: Some(name.clone()),
                                t_result,
                                in_cmd: cmd,
                                cmd_prog,
                                in_file: file,
                                in_pattern: pattern,
                                in_url: url,
                                in_desc: desc,
                                in_extra,
                                is_error: Some(err),
                                ts_result,
                                model: model.clone(),
                                ts,
                                cwd: cwd.clone(),
                                ..Default::default()
                            };
                            append(&mut app, &r)?;
                            rows += 1;
                        }
                        // **The result is already folded into the call.**
                        "function_call_output" => {}
                        _ => {
                            rows += route_meta(
                                &mut app_session, &mut app_version,
                                "codex",
                                producer_version.clone(),
                                &session, "", "",
                                "meta",
                                ts,
                                &serde_json::to_string(p).unwrap_or_default(),
                            )?;
                        }
                    }
                }
                "token_usage_record" => {
                    // **The usage belongs to the model turn, not to the
                    // message text.** A turn that only called tools has no
                    // assistant message — and without this row its tokens
                    // are lost (74% of them, measured). So the turn gets a
                    // row of its own, carrying the usage.
                    let response_id = p
                        .get("response_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if !response_id.is_empty() && !turns_seen.contains(&response_id) {
                        turns_seen.insert(response_id.clone());
                        let u = p.get("usage");
                        let g = |k: &str| u.and_then(|u| u.get(k)).and_then(Value::as_i64).unwrap_or(0);
                        let r = Row {
                            producer: "codex".to_string(),
                            producer_version: producer_version.clone(),
                            provider: provider.clone(),
                            session_id: session.clone(),
                            src_id: format!("{response_id}_msg"),
                            kind: "message".to_string(),
                        turn_id: turn_anchor.clone(),
                            msg_type: Some("model_turn".to_string()),
                            role: Some("assistant".to_string()),
                            model: model.clone(),
                            response_id: Some(response_id.clone()),
                            ts,
                            usage_input_tokens: Some(g("input_tokens")),
                            usage_output_tokens: Some(g("output_tokens")),
                            usage_cache_read_input_tokens: Some(g("cached_input_tokens")),
                            usage_cache_write_input_tokens: Some(g("cache_write_input_tokens")),
                            usage_reasoning_output_tokens: Some(g("reasoning_output_tokens")),
                            cwd: cwd.clone(),
                            ..Default::default()
                        };
                        append(&mut app, &r)?;
                        rows += 1;
                    }
                }
                "world_state" => {
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "codex",
                        producer_version.clone(),
                        &session, "", "",
                        "world_state",
                        ts,
                        &serde_json::to_string(p).unwrap_or_default(),
                    )?;
                }
                "event_msg" => {
                    let et = p.get("type").and_then(Value::as_str).unwrap_or("");
                    // **The event stream repeats the items** — the tokens are
                    // in `token_usage_record`, and the words are in
                    // `response_item`. Only the turns' own facts are kept.
                    if matches!(et, "token_count" | "item_completed" | "task_complete") {
                        continue;
                    }
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "codex",
                        producer_version.clone(),
                        &session, "", "",
                        et,
                        ts,
                        &serde_json::to_string(p).unwrap_or_default(),
                    )?;
                }
                _ => {
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "codex",
                        producer_version.clone(),
                        &session, "", "",
                        "meta",
                        ts,
                        &serde_json::to_string(p).unwrap_or_default(),
                    )?;
                }
            }
            if rows % 1_000 == 0 {
                app.flush()?;
            }
        }
    }
    app.flush()?;
    Ok((rows, text_bytes))
}

/// **Codex's tool arguments** — its shell tool calls the command `cmd` and
/// gives the directory as `workdir`.
fn codex_args(
    args: Option<&Value>,
) -> ToolArgs {
    let o = match args.and_then(|e| e.as_object()) {
        Some(o) => o,
        None => return (None, None, None, None, None),
    };
    (
        o.get("cmd").and_then(Value::as_str).map(str::to_string),
        None,
        o.get("pattern").and_then(Value::as_str).map(str::to_string),
        o.get("url").and_then(Value::as_str).map(str::to_string),
        o.get("description").and_then(Value::as_str).map(str::to_string),
    )
}

/// **The rest of Codex's tool arguments** — `workdir` and the rest.
fn codex_extra(args: Option<&Value>) -> Option<String> {
    let o = args.and_then(|e| e.as_object())?;
    let mut rest = o.clone();
    for k in ["cmd", "pattern", "url", "description"] {
        rest.remove(k);
    }
    if rest.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&Value::Object(rest)).unwrap_or_default())
    }
}

/// **The rows by producer.**
fn producers(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt =
        conn.prepare("SELECT producer, count(*) FROM agent_event GROUP BY 1 ORDER BY 2 DESC")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get(1)?));
    }
    Ok(out)
}

/// **Pi's sessions** — JSONL, one entry per line, the first line the header.
///
/// Three rules: the tool result is a message of its own, so the merge
/// happens across entries by `toolCallId`; the tree is real (`parentId`),
/// and one file can hold several trees; the tokens are on the assistant
/// message, exactly where Claude Code puts them.
fn write_pi(conn: &Connection, files: &[PathBuf]) -> Result<(u64, u64)> {
    let mut app = conn.appender("agent_event")?;
    // **The turn is the source's own** -- the user entry's id.
    let mut turn_anchor: Option<String> = None;
    let mut app_session = conn.appender("agent_session_fact")?;
    let mut app_version = conn.appender("agent_file_version")?;
    let mut rows = 0u64;
    let mut text_bytes = 0u64;

    // **The first pass** — the results, keyed by the call they answer.
    let mut results: HashMap<(String, String), Result_> = HashMap::new();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        let Some(header) = pi_header(&lines) else { continue };
        let session = header.id.clone();
        for line in lines {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v.get("type").and_then(Value::as_str) != Some("message") {
                continue;
            }
            let Some(m) = v.get("message") else { continue };
            if m.get("role").and_then(Value::as_str) != Some("toolResult") {
                continue;
            }
            let call_id = m.get("toolCallId").and_then(Value::as_str).unwrap_or_default().to_string();
            let ts = m
                .get("timestamp")
                .and_then(Value::as_i64)
                .or_else(|| v.get("timestamp").and_then(Value::as_str).and_then(ts_of))
                .unwrap_or(0);
            let text = result_text(m.get("content"));
            let is_error = m.get("isError").and_then(Value::as_bool).unwrap_or(false);
            results.insert((session.clone(), call_id), (ts, text, is_error, None, None, None, None));
        }
    }

    // **The second pass** — every entry.
    for path in files {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        let Some(header) = pi_header(&lines) else { continue };
        let session = header.id.clone();

        // **The header itself** — the session's own facts.
        rows += route_meta(
            &mut app_session, &mut app_version,
            "pi",
            None,
            &session, "", "",
            "session",
            None,
            &serde_json::to_string(&header.raw).unwrap_or_default(),
        )?;

        for line in lines {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let etype = v.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
            if etype == "session" {
                continue;
            }
            let src_id = v.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let src_parent_id =
                v.get("parentId").and_then(Value::as_str).unwrap_or_default().to_string();
            let ts = v.get("timestamp").and_then(Value::as_str).and_then(ts_of);
            let entry_ts = ts.and_then(|t| chrono::DateTime::from_timestamp_millis(t).map(|d| d.naive_utc()));

            let m = v.get("message");
            let role = m.and_then(|m| m.get("role")).and_then(Value::as_str).unwrap_or("");

            // **A tool result is not a row of its own** — it belongs to the
            // call it answers.
            if role == "toolResult" {
                continue;
            }

            // **A user entry starts a turn.**
            if role == "user" && !src_id.is_empty() {
                turn_anchor = Some(src_id.clone());
            }

            let usage = m.and_then(|m| m.get("usage"));
            let ug = |k: &str| usage.and_then(|u| u.get(k)).and_then(Value::as_i64).unwrap_or(0);
            let model = m.and_then(|m| m.get("model")).and_then(Value::as_str).map(str::to_string);
            let provider = m.and_then(|m| m.get("provider")).and_then(Value::as_str).map(str::to_string);

            let kind = match etype.as_str() {
                "message" => "message",
                "compaction" => "compaction",
                _ => "meta",
            };

            // **The message row.**
            if kind == "message" {
                let r = Row {
                    producer: "pi".to_string(),
                                        session_id: session.clone(),
                    slug: header.slug.clone().unwrap_or_default(),
                    src_id: src_id.clone(),
                    src_parent_id: src_parent_id.clone(),
                    kind: "message".to_string(),
                    turn_id: turn_anchor.clone(),
                    msg_type: Some(etype.clone()),
                    role: Some(role.to_string()),
                    model: model.clone(),
                    provider: provider.clone(),
                    ts: entry_ts,
                    usage_input_tokens: Some(ug("input")),
                    usage_output_tokens: Some(ug("output")),
                    usage_cache_read_input_tokens: Some(ug("cacheRead")),
                    usage_cache_write_input_tokens: Some(ug("cacheWrite")),
                    usage_reasoning_output_tokens: Some(ug("reasoning")),
                    cwd: Some(header.cwd.clone()),
                    response_id: m
                        .and_then(|m| m.get("responseId"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    stop_reason: m
                        .and_then(|m| m.get("stopReason"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    attrs: rest_of_pi(&v),
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
            } else {
                let r = Row {
                    producer: "pi".to_string(),
                                        session_id: session.clone(),
                    slug: header.slug.clone().unwrap_or_default(),
                    src_id: src_id.clone(),
                    src_parent_id: src_parent_id.clone(),
                    kind: kind.to_string(),
                    turn_id: turn_anchor.clone(),
                    msg_type: Some(etype.clone()),
                    ts: entry_ts,
                    cwd: Some(header.cwd.clone()),
                    attrs: Some(serde_json::to_string(&v).unwrap_or_default()),
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
                continue;
            }

            // **The blocks** — the message's own content.
            let blocks: Vec<Value> = match m.and_then(|m| m.get("content")) {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::String(x)) => vec![Value::String(x.clone())],
                _ => vec![],
            };
            for (ord, b) in blocks.iter().enumerate() {
                let ord = ord as i16;
                let (bkind, call_id, tool_name, body, extra) = match b {
                    Value::String(x) => ("text", "", "", Some(x.clone()), None),
                    Value::Object(_) => {
                        let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                        match bt {
                            "text" => ("text", "", "", b.get("text").and_then(Value::as_str).map(str::to_string), None),
                            "thinking" => ("thinking", "", "", b.get("thinking").and_then(Value::as_str).map(str::to_string), None),
                            "toolCall" => (
                                "tool_call",
                                b.get("id").and_then(Value::as_str).unwrap_or(""),
                                b.get("name").and_then(Value::as_str).unwrap_or(""),
                                None,
                                b.get("arguments").cloned(),
                            ),
                            _ => continue,
                        }
                    }
                    _ => continue,
                };
                let (cmd, file, pattern, url, desc) = pi_args(extra.as_ref());
                let in_extra = pi_extra(extra.as_ref());
                let cmd_prog = split_command(cmd.as_deref());
                let (t_text, t_thinking) = if bkind == "thinking" {
                    (None, body.clone())
                } else {
                    (body.clone(), None)
                };
                let (ts_result, t_result, err) = if bkind == "tool_call" {
                    match results.get(&(session.clone(), call_id.to_string())) {
                        Some((rts, rtext, rerr, ..)) => (
                            chrono::DateTime::from_timestamp_millis(*rts).map(|t| t.naive_utc()),
                            rtext.clone(),
                            *rerr,
                        ),
                        None => (None, None, false),
                    }
                } else {
                    (None, None, false)
                };
                let duration_ms = match (ts_result, ts) {
                    (Some(r), Some(c)) => (r.and_utc().timestamp_millis() - c).max(0),
                    _ => 0,
                };
                text_bytes += t_text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_thinking.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                text_bytes += t_result.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                let r = Row {
                    producer: "pi".to_string(),
                                        session_id: session.clone(),
                    slug: header.slug.clone().unwrap_or_default(),
                    src_id: src_id.clone(),
                    src_parent_id: src_parent_id.clone(),
                    kind: bkind.to_string(),
                    turn_id: turn_anchor.clone(),
                    ord,
                    msg_type: Some(etype.clone()),
                    call_id: Some(call_id.to_string()),
                    tool_name: Some(tool_name.to_string()),
                    t_text,
                    t_thinking,
                    t_result,
                    in_cmd: cmd,
                    cmd_prog,
                    in_file: file,
                    in_pattern: pattern,
                    in_url: url,
                    in_desc: desc,
                    in_extra,
                    is_error: Some(err),
                    ts_result,
                    duration_ms: Some(duration_ms),
                    cwd: Some(header.cwd.clone()),
                    model: model.clone(),
                    provider: provider.clone(),
                    ts: entry_ts,
                    ..Default::default()
                };
                append(&mut app, &r)?;
                rows += 1;
            }
        }
        if rows % 1_000 == 0 {
            app.flush()?;
        }
    }
    app.flush()?;
    Ok((rows, text_bytes))
}

/// **Pi's header** — the first line of the file.
struct PiHeader {
    id: String,
    cwd: String,
    slug: Option<String>,
    /// **The version is parsed but not used** — it is here so the shape of
    /// the header is the whole of it.
    #[expect(dead_code)]
    version: Option<String>,
    raw: Value,
}

fn pi_header(lines: &[&str]) -> Option<PiHeader> {
    for line in lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v.get("type").and_then(Value::as_str) != Some("session") {
            continue;
        }
        return Some(PiHeader {
            id: v.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
            cwd: v.get("cwd").and_then(Value::as_str).unwrap_or_default().to_string(),
            slug: v.get("slug").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            version: v.get("version").and_then(Value::as_str).map(str::to_string),
            raw: v,
        });
    }
    None
}

/// **Pi's tool arguments** — the keys its own tools use.
fn pi_args(extra: Option<&Value>) -> ToolArgs {
    let o = match extra.and_then(|e| e.as_object()) {
        Some(o) => o,
        None => return (None, None, None, None, None),
    };
    (
        o.get("command").and_then(Value::as_str).map(str::to_string),
        o.get("path").and_then(Value::as_str).map(str::to_string),
        o.get("pattern").and_then(Value::as_str).map(str::to_string),
        o.get("url").and_then(Value::as_str).map(str::to_string),
        o.get("description").and_then(Value::as_str).map(str::to_string),
    )
}

/// **The rest of Pi's tool arguments** — the keys no column took.
fn pi_extra(extra: Option<&Value>) -> Option<String> {
    let o = extra.and_then(|e| e.as_object())?;
    let mut rest = o.clone();
    for k in ["command", "path", "pattern", "url", "description"] {
        rest.remove(k);
    }
    if rest.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&Value::Object(rest)).unwrap_or_default())
    }
}

/// **The open column, for Pi** — the keys of the entry no column took.
fn rest_of_pi(v: &Value) -> Option<String> {
    let obj = v.as_object()?;
    let mut map = serde_json::Map::new();
    for (k, val) in obj {
        if matches!(
            k.as_str(),
            "type" | "id" | "parentId" | "timestamp" | "message"
        ) {
            continue;
        }
        map.insert(k.clone(), val.clone());
    }
    if let Some(m) = v.get("message").and_then(|m| m.as_object()) {
        let mut mm = serde_json::Map::new();
        for (k, val) in m {
            if matches!(
                k.as_str(),
                "role" | "content" | "model" | "provider" | "usage" | "api"
                    | "responseId" | "stopReason" | "timestamp"
            ) {
                continue;
            }
            mm.insert(k.clone(), val.clone());
        }
        if !mm.is_empty() {
            map.insert("message".to_string(), Value::Object(mm));
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&Value::Object(map)).unwrap_or_default())
    }
}

/// **OpenCode's store** — SQLite, and it has been three shapes: JSON files
/// (v0), the tables `session` / `message` / `part` (v1), and the tables
/// `session_v2` / `session_message` / `session_part` (v2). The adapter reads
/// the shape it finds and fills the same columns either way.
fn write_opencode(conn: &Connection, db_path: &Path) -> Result<(u64, u64)> {
    use rusqlite::{Connection as Sqlite, OpenFlags};
    let sql = Sqlite::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut app = conn.appender("agent_event")?;
    let mut app_session = conn.appender("agent_session_fact")?;
    let mut app_version = conn.appender("agent_file_version")?;
    let mut rows = 0u64;
    let mut text_bytes = 0u64;
    // **The turn is the source's own** -- the user message's id.
    let mut turn_anchor: Option<String> = None;

    let has = |name: &str| -> bool {
        sql.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
            [name],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    };
    let v2 = has("session_v2") && has("session_message");
    let (sessions, messages, parts) = if v2 {
        ("session_v2", "session_message", "session_part")
    } else {
        ("session", "message", "part")
    };

    // **The sessions** — the facts every row of that session carries.
    let mut meta: HashMap<String, SessionMeta> = HashMap::new();
    {
        let mut stmt = sql.prepare(&format!("SELECT id, parent_id, directory, version FROM {sessions}"))?;
        let mut q = stmt.query([])?;
        while let Some(row) = q.next()? {
            let id: String = row.get(0)?;
            let parent: Option<String> = row.get(1)?;
            let dir: Option<String> = row.get(2)?;
            let ver: Option<String> = row.get(3)?;
            meta.insert(id.clone(), (parent, dir, ver));
        }
    }

    // **The session rows themselves.**
    {
        let mut stmt = sql.prepare(&format!("SELECT id, parent_id, slug, directory, title, version FROM {sessions}"))?;
        let mut q = stmt.query([])?;
        while let Some(row) = q.next()? {
            let id: String = row.get(0)?;
            let parent: Option<String> = row.get(1)?;
            let slug: Option<String> = row.get(2)?;
            let dir: Option<String> = row.get(3)?;
            let title: Option<String> = row.get(4)?;
            let ver: Option<String> = row.get(5)?;
            let r = Row {
                producer: "opencode".to_string(),
                producer_version: ver.clone(),
                session_id: id.clone(),
                slug: slug.clone().unwrap_or_default(),
                parent_session_id: parent.clone(),
                kind: "meta".to_string(),
                turn_id: turn_anchor.clone(),
                msg_type: Some("session".to_string()),
                cwd: dir.clone(),
                attrs: Some(
                    serde_json::json!({ "title": title, "slug": slug }).to_string(),
                ),
                ..Default::default()
            };
            append(&mut app, &r)?;
            rows += 1;
        }
    }

    // **The messages.**
    let mut msg_time: HashMap<String, i64> = HashMap::new();
    {
        let mut stmt = sql.prepare(&format!("SELECT id, session_id, time_created, data FROM {messages} ORDER BY time_created"))?;
        let mut q = stmt.query([])?;
        while let Some(row) = q.next()? {
            let id: String = row.get(0)?;
            let session: String = row.get(1)?;
            let time_created: i64 = row.get(2)?;
            let data: String = row.get(3)?;
            let Ok(d) = serde_json::from_str::<Value>(&data) else { continue };
            msg_time.insert(id.clone(), time_created);
            let (parent, dir, ver) = meta.get(&session).cloned().unwrap_or((None, None, None));
            // **A user message starts a turn** -- its own id is the anchor.
            let role = d.get("role").and_then(Value::as_str).unwrap_or_default().to_string();
            if role == "user" {
                turn_anchor = Some(id.clone());
            }
            let tokens = d.get("tokens");
            let tg = |k: &str| tokens.and_then(|t| t.get(k)).and_then(Value::as_i64).unwrap_or(0);
            let cache = tokens.and_then(|t| t.get("cache"));
            let r = Row {
                producer: "opencode".to_string(),
                producer_version: ver.clone(),
                session_id: session.clone(),
                slug: d.get("slug").and_then(Value::as_str).unwrap_or_default().to_string(),
                src_id: id.clone(),
                src_parent_id: d
                    .get("parentID")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                parent_session_id: parent.clone(),
                kind: "message".to_string(),
                turn_id: turn_anchor.clone(),
                msg_type: Some("message".to_string()),
                role: d.get("role").and_then(Value::as_str).map(str::to_string),
                model: d.get("modelID").and_then(Value::as_str).map(str::to_string),
                provider: d.get("providerID").and_then(Value::as_str).map(str::to_string),
                ts: chrono::DateTime::from_timestamp_millis(time_created).map(|t| t.naive_utc()),
                usage_input_tokens: Some(tg("input")),
                usage_output_tokens: Some(tg("output")),
                usage_reasoning_output_tokens: Some(tg("reasoning")),
                usage_cache_read_input_tokens: Some(
                    cache.and_then(|c| c.get("read")).and_then(Value::as_i64).unwrap_or(0),
                ),
                usage_cache_write_input_tokens: Some(
                    cache.and_then(|c| c.get("write")).and_then(Value::as_i64).unwrap_or(0),
                ),
                cwd: dir.clone(),
                stop_reason: d.get("finish").and_then(Value::as_str).map(str::to_string),
                ..Default::default()
            };
            append(&mut app, &r)?;
            rows += 1;
        }
    }

    // **The parts.**
    {
        let mut stmt = sql.prepare(&format!("SELECT id, message_id, session_id, data FROM {parts} ORDER BY time_created"))?;
        let mut q = stmt.query([])?;
        let mut ord_of: HashMap<String, i16> = HashMap::new();
        while let Some(row) = q.next()? {
            let id: String = row.get(0)?;
            let message_id: String = row.get(1)?;
            let session: String = row.get(2)?;
            let data: String = row.get(3)?;
            let Ok(d) = serde_json::from_str::<Value>(&data) else { continue };
            let ptype = d.get("type").and_then(Value::as_str).unwrap_or("").to_string();
            let ord = {
                let e = ord_of.entry(message_id.clone()).or_insert(-1);
                *e += 1;
                *e
            };
            let (parent, dir, ver) = meta.get(&session).cloned().unwrap_or((None, None, None));
            // **A user message starts a turn** -- its own id is the anchor.
            let role = d.get("role").and_then(Value::as_str).unwrap_or_default().to_string();
            if role == "user" {
                turn_anchor = Some(id.clone());
            }
            let ts = msg_time.get(&message_id).copied();
            let ts = ts.and_then(|t| chrono::DateTime::from_timestamp_millis(t).map(|d| d.naive_utc()));

            match ptype.as_str() {
                "text" | "reasoning" => {
                    let text = d
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    text_bytes += text.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                    let is_thinking = ptype == "reasoning";
                    let r = Row {
                        producer: "opencode".to_string(),
                        producer_version: ver.clone(),
                        session_id: session.clone(),
                        src_id: id.clone(),
                        src_parent_id: message_id.clone(),
                        parent_session_id: parent.clone(),
                        kind: if is_thinking { "thinking" } else { "text" }.to_string(),
                        turn_id: turn_anchor.clone(),
                        ord,
                        msg_type: Some("message".to_string()),
                        t_text: if is_thinking { None } else { text.clone() },
                        t_thinking: if is_thinking { text.clone() } else { None },
                        cwd: dir.clone(),
                        ts,
                        ..Default::default()
                    };
                    append(&mut app, &r)?;
                    rows += 1;
                }
                "tool" => {
                    let state = d.get("state");
                    let input = state.and_then(|s| s.get("input")).cloned();
                    let (cmd, file, pattern, url, desc) = opencode_args(input.as_ref());
                    let in_extra = opencode_extra(input.as_ref());
                    let cmd_prog = split_command(cmd.as_deref());
                    let output = state
                        .and_then(|s| s.get("output"))
                        .map(|o| match o {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        });
                    let status = state.and_then(|s| s.get("status")).and_then(Value::as_str);
                    let start = state
                        .and_then(|s| s.get("time"))
                        .and_then(|t| t.get("start"))
                        .and_then(Value::as_i64);
                    let end = state
                        .and_then(|s| s.get("time"))
                        .and_then(|t| t.get("end"))
                        .and_then(Value::as_i64);
                    text_bytes += output.as_ref().map(|t| t.len()).unwrap_or(0) as u64;
                    let r = Row {
                        producer: "opencode".to_string(),
                        producer_version: ver.clone(),
                        session_id: session.clone(),
                        src_id: id.clone(),
                        src_parent_id: message_id.clone(),
                        parent_session_id: parent.clone(),
                        kind: "tool_call".to_string(),
                        turn_id: turn_anchor.clone(),
                        ord,
                        msg_type: Some("message".to_string()),
                        call_id: d.get("callID").and_then(Value::as_str).map(str::to_string),
                        tool_name: d.get("tool").and_then(Value::as_str).map(str::to_string),
                        t_result: output,
                        in_cmd: cmd,
                        cmd_prog,
                        in_file: file,
                        in_pattern: pattern,
                        in_url: url,
                        in_desc: desc,
                        in_extra,
                        is_error: Some(matches!(status, Some("error"))),
                        ts_result: end
                            .and_then(|t| chrono::DateTime::from_timestamp_millis(t).map(|d| d.naive_utc())),
                        duration_ms: match (start, end) {
                            (Some(s), Some(e)) => Some((e - s).max(0)),
                            _ => None,
                        },
                        cwd: dir.clone(),
                        ts,
                        ..Default::default()
                    };
                    append(&mut app, &r)?;
                    rows += 1;
                }
                _ => {
                    let _ = route_meta(
                        &mut app_session, &mut app_version,
                        "opencode",
                        ver.clone(),
                        &session, "", "",
                        "meta",
                        ts,
                        &data.clone(),
                    )?;
                }
            }
            if rows % 1_000 == 0 {
                app.flush()?;
            }
        }
    }
    app.flush()?;
    Ok((rows, text_bytes))
}

/// **OpenCode's tool arguments** — the keys its own tools use.
fn opencode_args(input: Option<&Value>) -> ToolArgs {
    let Some(o) = input.and_then(|e| e.as_object()) else {
        return (None, None, None, None, None);
    };
    (
        o.get("command").and_then(Value::as_str).map(str::to_string),
        o.get("filePath").and_then(Value::as_str).map(str::to_string),
        o.get("pattern").and_then(Value::as_str).map(str::to_string),
        o.get("url").and_then(Value::as_str).map(str::to_string),
        o.get("description").and_then(Value::as_str).map(str::to_string),
    )
}

/// **The rest of OpenCode's tool arguments.**
fn opencode_extra(input: Option<&Value>) -> Option<String> {
    let o = input.and_then(|e| e.as_object())?;
    let mut rest = o.clone();
    for k in ["command", "filePath", "pattern", "url", "description"] {
        rest.remove(k);
    }
    if rest.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&Value::Object(rest)).unwrap_or_default())
    }
}

/// **A command, split into its program and its arguments.**
fn split_command(cmd: Option<&str>) -> Option<String> {
    let c = cmd?;
    Some(c.split_whitespace().next().unwrap_or_default().to_string())
}

/// **Does this line only carry a tool's answer?**
///
/// Claude Code hands a tool's result back as a *user* line. The result
/// itself is already on the call row — the row that says what was called
/// and what came back — so the line that carries it says nothing else.
/// It is the same fact twice, and the table keeps it once.
fn carries_tool_result(v: &Value) -> bool {
    let Some(msg) = v.get("message") else { return false };
    let Some(Value::Array(items)) = msg.get("content") else { return false };
    items.iter().any(|c| {
        c.get("type").and_then(Value::as_str) == Some("tool_result")
    })
}

/// **A timestamp, in milliseconds.**
fn ts_of(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// **One row** — every field of it, so the append has one place to count.
/// **A session's own fact** — one row of `agent_session_fact`.
struct SessionFact {
    producer: String,
    producer_version: Option<String>,
    session_id: String,
    agent_id: String,
    slug: String,
    fact: String,
    ts: Option<chrono::NaiveDateTime>,
    value: Option<String>,
}

/// **A file's version** — one row of `agent_file_version`.
struct FileVersion {
    producer: String,
    session_id: String,
    file_path: String,
    version: Option<i32>,
    backup_file_name: Option<String>,
    ts: Option<chrono::NaiveDateTime>,
}

#[derive(Default)]
struct Row {
    producer: String,
    producer_version: Option<String>,
    provider: Option<String>,
    session_id: String,
    agent_id: String,
    slug: String,
    src_id: String,
    src_parent_id: String,
    parent_session_id: Option<String>,
    parent_call_id: Option<String>,
    kind: String,
    ord: i16,
    /// **The turn this row belongs to** — the last user input before it.
    turn_id: Option<String>,
    /// **The prompt this row answers** — the transcript's own `promptId`.
    prompt_id: Option<String>,
    msg_type: Option<String>,
    role: Option<String>,
    model: Option<String>,
    ts: Option<chrono::NaiveDateTime>,
    usage_input_tokens: Option<i64>,
    usage_output_tokens: Option<i64>,
    usage_cache_read_input_tokens: Option<i64>,
    usage_cache_write_input_tokens: Option<i64>,
    usage_reasoning_output_tokens: Option<i64>,
    cache_5m: Option<i64>,
    cache_1h: Option<i64>,
    cwd: Option<String>,
    git_branch: Option<String>,
    is_sidechain: Option<bool>,
    user_type: Option<String>,
    entrypoint: Option<String>,
    request_id: Option<String>,
    response_id: Option<String>,
    service_tier: Option<String>,
    stop_reason: Option<String>,
    is_api_error: Option<bool>,
    permission_mode: Option<String>,
    call_id: Option<String>,
    tool_name: Option<String>,
    /// **The payload, carried in four parts** — what was said, what was
    /// thought, what was asked, what came back. The table has one column
    /// for all four; the parts are joined there, in `append`.
    t_text: Option<String>,
    t_thinking: Option<String>,
    t_thinking_sig: Option<String>,
    t_result: Option<String>,
    in_cmd: Option<String>,
    cmd_prog: Option<String>,
    in_file: Option<String>,
    in_pattern: Option<String>,
    in_url: Option<String>,
    in_query: Option<String>,
    in_desc: Option<String>,
    in_extra: Option<String>,
    is_error: Option<bool>,
    ts_result: Option<chrono::NaiveDateTime>,
    duration_ms: Option<i64>,
    result_stderr: Option<String>,
    result_original: Option<String>,
    result_patch: Option<String>,
    result_interrupted: Option<bool>,
    attrs: Option<String>,
}

/// **The one place the row meets the table** — the order of the fields here
/// is the order of the `CREATE TABLE` above.
fn append(app: &mut duckdb::Appender, r: &Row) -> Result<()> {
    app.append_row(params![
        r.producer, r.producer_version, r.provider,
        r.session_id, r.agent_id, r.slug, r.src_id, r.src_parent_id,
        r.parent_session_id, r.parent_call_id,
        r.kind,
        type_of(&r.kind, r.role.as_deref()),
        status_of(
            r.is_error.unwrap_or(false),
            r.result_interrupted.unwrap_or(false),
            r.t_result.as_deref(),
        ),
        r.ord, r.turn_id, r.prompt_id,
        r.msg_type, r.role, r.model, r.ts,
        r.usage_input_tokens, r.usage_output_tokens,
        r.usage_cache_read_input_tokens, r.usage_cache_write_input_tokens,
        r.usage_reasoning_output_tokens,
        r.cache_5m, r.cache_1h,
        r.cwd, r.git_branch, r.is_sidechain, r.user_type, r.entrypoint,
        r.request_id, r.response_id, r.service_tier, r.stop_reason, r.is_api_error,
        r.permission_mode,
        r.call_id, r.tool_name,
        body_of(
            r.t_text.as_deref(),
            r.t_thinking.as_deref(),
            r.in_extra.as_deref(),
            r.t_result.as_deref(),
        ),
        r.t_thinking_sig,
        r.in_cmd, r.cmd_prog, r.in_file, r.in_pattern, r.in_url, r.in_query,
        r.in_desc,
        r.ts_result, r.duration_ms,
        r.result_stderr, r.result_original, r.result_patch, r.result_interrupted,
        r.attrs,
    ])?;
    Ok(())
}

/// **Where a metadata line belongs.**
///
/// A line that says something about the *session* — the title it was
/// given, the permission mode it ran under, the skills attached to it —
/// is a session's own fact. A line that points at a file's backup is a
/// file's version. Neither is a step in the work, so neither is an event:
/// they go to their own tables, and the event table keeps only what
/// happened.
#[allow(clippy::too_many_arguments)]
fn meta_to_facts(
    producer: &str,
    producer_version: Option<String>,
    session_id: &str,
    agent_id: &str,
    slug: &str,
    fact: &str,
    ts: Option<chrono::NaiveDateTime>,
    attrs: &str,
) -> (Vec<SessionFact>, Vec<FileVersion>) {
    let mut facts = Vec::new();
    let mut versions = Vec::new();
    // **The file snapshots are a list of files, not a payload.**
    let parsed: Option<Value> = serde_json::from_str(attrs).ok();
    let backups = parsed
        .as_ref()
        .and_then(|v| v.get("snapshot"))
        .and_then(|s| s.get("trackedFileBackups"))
        .and_then(|b| b.as_object());
    if let Some(backups) = backups {
        for (path, info) in backups {
            versions.push(FileVersion {
                producer: producer.to_string(),
                session_id: session_id.to_string(),
                file_path: path.clone(),
                version: info.get("version").and_then(Value::as_i64).map(|v| v as i32),
                backup_file_name: info
                    .get("backupFileName")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                ts: info
                    .get("backupTime")
                    .and_then(Value::as_str)
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|t| t.with_timezone(&chrono::Utc).naive_utc())
                    .or(ts),
            });
        }
        return (facts, versions);
    }
    // **The last prompt's text is already in the event table.** The fact
    // only needs the id — the text is a duplicate of a row we keep.
    let value = if fact == "last-prompt" {
        match &parsed {
            Some(Value::Object(map)) => {
                let mut m = map.clone();
                m.remove("lastPrompt");
                Some(Value::Object(m).to_string())
            }
            _ => Some(attrs.to_string()),
        }
    } else {
        Some(attrs.to_string())
    };
    facts.push(SessionFact {
        producer: producer.to_string(),
        producer_version,
        session_id: session_id.to_string(),
        agent_id: agent_id.to_string(),
        slug: slug.to_string(),
        fact: fact.to_string(),
        ts,
        value,
    });
    (facts, versions)
}

/// **A metadata line, to the table it belongs in.**
#[allow(clippy::too_many_arguments)]
fn route_meta(
    app_session: &mut duckdb::Appender,
    app_version: &mut duckdb::Appender,
    producer: &str,
    producer_version: Option<String>,
    session_id: &str,
    agent_id: &str,
    slug: &str,
    fact: &str,
    ts: Option<chrono::NaiveDateTime>,
    payload: &str,
) -> Result<u64> {
    let (facts, versions) = meta_to_facts(
        producer, producer_version, session_id, agent_id, slug, fact, ts, payload,
    );
    for f in &facts {
        append_session(app_session, f)?;
    }
    for v in &versions {
        append_version(app_version, v)?;
    }
    Ok((facts.len() + versions.len()) as u64)
}

/// **A session fact meets its table.**
fn append_session(app: &mut duckdb::Appender, f: &SessionFact) -> Result<()> {
    app.append_row(params![
        f.producer, f.producer_version, f.session_id, f.agent_id, f.slug, f.fact, f.ts, f.value,
    ])?;
    Ok(())
}

/// **A file version meets its table.**
fn append_version(app: &mut duckdb::Appender, v: &FileVersion) -> Result<()> {
    app.append_row(params![
        v.producer, v.session_id, v.file_path, v.version, v.backup_file_name, v.ts,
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
        ("the cost of one session", "SELECT model, sum(usage_output_tokens), sum(usage_cache_read_input_tokens) FROM agent_event WHERE kind='message' AND session_id=(SELECT session_id FROM agent_event WHERE kind='message' GROUP BY 1 ORDER BY count(*) DESC LIMIT 1) GROUP BY 1"),
        ("the calls that failed", "SELECT tool_name, count(*) FROM agent_event WHERE type='tool' AND status='failed' GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("the calls the user refused", "SELECT tool_name, count(*) FROM agent_event WHERE status='blocked_by_user' GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("the slowest calls", "SELECT tool_name, duration_ms FROM agent_event WHERE kind='tool_call' ORDER BY duration_ms DESC LIMIT 1"),
        ("who touched a file", "SELECT tool_name, count(*) FROM agent_event WHERE in_file IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("a search through the text", "SELECT count(*) FROM agent_event WHERE body LIKE '%DuckDB%'"),
        ("the thinking, by session", "SELECT slug, sum(length(body)) FROM agent_event WHERE type='thinking' GROUP BY 1 ORDER BY 2 DESC LIMIT 1"),
        ("the turns", "SELECT count(DISTINCT turn_id) FROM agent_event WHERE turn_id <> ''"),
        ("the sub-agents", "SELECT count(DISTINCT agent_id) FROM agent_event WHERE agent_id <> ''"),
        ("what each agent did", "SELECT producer, kind, count(*) FROM agent_event GROUP BY 1, 2 ORDER BY 1, 3 DESC"),
        ("the tokens, per agent", "SELECT producer, sum(usage_input_tokens), sum(usage_output_tokens), sum(usage_cache_read_input_tokens) FROM agent_event WHERE kind = 'message' GROUP BY 1 ORDER BY 1"),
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

/// **The open column** — the keys of the line that no column took.
///
/// The columns are the closed set the questions are asked of; this is the
/// open set: everything the transcript carries that is rare, nested, or
/// only worth keeping in one piece.
fn rest_of_line(v: &Value, msg: Option<&Value>) -> Option<String> {
    let mut map = serde_json::Map::new();
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            if matches!(
                k.as_str(),
                "uuid" | "parentUuid" | "sessionId" | "agentId" | "slug" | "cwd"
                | "gitBranch" | "timestamp" | "type" | "isSidechain" | "userType"
                | "entrypoint" | "version" | "requestId" | "permissionMode" | "message"
                | "toolUseResult" | "promptId"
            ) {
                continue;
            }
            map.insert(k.clone(), val.clone());
        }
    }
    if let Some(m) = msg.and_then(|m| m.as_object()) {
        let mut mm = serde_json::Map::new();
        for (k, val) in m {
            if matches!(
                k.as_str(),
                "content" | "role" | "model" | "id" | "service_tier" | "stop_reason" | "type"
            ) {
                continue;
            }
            if k == "usage" {
                let mut um = serde_json::Map::new();
                if let Some(u) = val.as_object() {
                    for (k2, v2) in u {
                        if matches!(
                            k2.as_str(),
                            "input_tokens" | "output_tokens" | "cache_read_input_tokens"
                                | "cache_creation_input_tokens" | "cache_creation"
                                | "output_tokens_details"
                        ) {
                            continue;
                        }
                        um.insert(k2.clone(), v2.clone());
                    }
                }
                if !um.is_empty() {
                    mm.insert("usage".to_string(), Value::Object(um));
                }
                continue;
            }
            mm.insert(k.clone(), val.clone());
        }
        if !mm.is_empty() {
            map.insert("message".to_string(), Value::Object(mm));
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&Value::Object(map)).unwrap_or_default())
    }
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
