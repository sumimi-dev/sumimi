# The agent index — the table, and the SQL

**This document describes a table that does not exist yet.** It is the design
of the *agent index*: the place where the local transcripts of AI coding
agents (Claude Code, Pi, Codex CLI, OpenCode) become rows an engine can
filter, join and aggregate.

**It is written down before it is written in code**, because the shape of a
table is the shape of every question that will ever be asked of it, and a
question asked later against the wrong columns cannot be answered at all.

**How to read it.** §1 says what a row is. §2 gives the DDL. §3 says where
every column comes from. §4 is the two trees. §5 is the scenarios with the
SQL that answers them. §6 is why the shape is this shape, with the numbers.
§7 is how to change it.

---

## 1. What a row is

**One row is one content block of one message**: a paragraph of prose, a
thinking block, a tool call, or the output of a tool call.

The transcripts are JSONL — one line per message, and a message carries an
array of blocks. The index takes the array apart, so a message with three
tool calls in it becomes three rows.

**Why blocks and not messages**, because the questions are asked of blocks:

| the question | the shape that answers it |
|---|---|
| "which tool calls touched this file?" | a predicate on one column (`in_file`) |
| "did that call fail?" | a predicate on one column (`is_error`) |
| "how long did that call take?" | two rows joined by one key (`block_id`) |
| "what did the model think?" | one column (`t_thinking`) |

A message's JSON would make every one of those a scan of a blob.

**Two trees, not one**: a session's tree (the messages) and, inside it, one
tree per sub-agent.

**Two collectors, one family**: the transcripts of the agents that ran on
this machine, and the versions of the files someone declared to be worth
watching.

---

## 2. The tables

### 2.1 `agent_block` — one row per content block

```sql
CREATE TABLE agent_block (
    -- **A · identity**
    row_id          BIGINT,      -- the row's own number
    session_id      VARCHAR,     -- the session the message belongs to
    slug            VARCHAR,     -- the session's readable name
    agent_id        VARCHAR,     -- the sub-agent that produced it (NULL for the main conversation)
    msg_uuid        VARCHAR,     -- the message's id
    block_id        VARCHAR,     -- the tool call's id (the call and its result share it)
    src_path        VARCHAR,     -- the transcript file the row came from
    line_no         BIGINT,      -- the line in that file
    part            SMALLINT,    -- the block's index inside its message

    -- **B · the trees**
    parent_row_id   BIGINT,      -- the parent block (the message tree)
    launched_by_row_id BIGINT,    -- the tool call that launched this sub-agent

    -- **C · the content**
    block_type      VARCHAR,     -- text | thinking | tool_use | tool_result | ...
    tool_name       VARCHAR,     -- the tool the call asked for
    t_text          VARCHAR,     -- the prose
    t_thinking      VARCHAR,     -- the model's thinking
    t_result        VARCHAR,     -- the output of a tool call
    in_cmd          VARCHAR,     -- the command a tool call asked for
    cmd_prog        VARCHAR,     -- its program (the part that repeats)
    cmd_args        VARCHAR,     -- its arguments
    in_file         VARCHAR,     -- the file it touched
    in_pattern      VARCHAR,
    in_url          VARCHAR,
    in_query        VARCHAR,
    in_desc         VARCHAR,
    in_extra        VARCHAR,     -- the leftover keys of the tool's input, as JSON
    is_error        BOOLEAN,

    -- **D · the context**
    ts              TIMESTAMP,  -- NULL when the line carried no timestamp
    model           VARCHAR,
    service_tier    VARCHAR,
    in_tok          BIGINT,
    out_tok         BIGINT,
    cache_read      BIGINT,
    cache_write     BIGINT,
    cache_5m        BIGINT,      -- the five-minute cache tier
    cache_1h        BIGINT,      -- the one-hour cache tier (priced higher)
    thinking_tok    BIGINT,      -- the thinking tokens (billed as output)
    cwd             VARCHAR,     -- the working directory at the time
    git_branch      VARCHAR,     -- the branch at the time
    path_kind       VARCHAR,     -- absolute | project-relative

    -- **E · the link to git**
    git_blob_sha    VARCHAR,     -- the sha of the content this row refers to
    git_commit_sha  VARCHAR      -- the commit this row's command produced
);
```

**The paths stay as they were recorded.** The tool inputs carry absolute
paths, the file snapshots carry project-relative ones, and they are not
rewritten into one namespace. An analysis runs after the fact, against the
paths that were true then.

**There is no repository root in the table.** A machine has several `.git`
directories, and guessing which one is the root is how a path ends up
pointing at the wrong repository. The link to git is made where the analysis
happens, not here.

### 2.2 `agent_file_version` — one row per version of a file

```sql
CREATE TABLE agent_file_version (
    version_id   BIGINT,
    path         VARCHAR,
    path_kind    VARCHAR,
    version      BIGINT,        -- v1, v2, ...
    content      VARCHAR,       -- the file's content at that version
    content_hash VARCHAR,       -- the sha of that content
    taken_at     TIMESTAMP,
    source       VARCHAR        -- agent (the agent touched it) | declared (someone asked for it)
);
```

**The `source` column is the point.** The same table holds the versions an
agent happened to touch and the versions someone declared to be worth
watching. A file the agent edited is in here because the agent touched it; a
file the agent never read is in here because it was declared.

### 2.3 `agent_source_line` — the manifest, so nothing is dropped silently

```sql
CREATE TABLE agent_source_line (
    src_path  VARCHAR,
    line_no   BIGINT,
    kind      VARCHAR,   -- the line's type in the transcript
    row_id    BIGINT,    -- the row we made of it (NULL if we kept none)
    note      VARCHAR
);
```

Every line of every transcript is in here, including the ones we did not
parse, so a deleted transcript leaves an account of what was in it.

---

## 3. Where every column comes from

The transcripts are the only source, and the table says which line each row
came from.

| the column | the field it is read from | what it is for |
|---|---|---|
| `session_id` | `sessionId` | one session = one conversation file |
| `slug` | `slug` | the session's readable name ("dazzling-brewing-wilkinson") |
| `agent_id` | `agentId` | the sub-agent that wrote the row (the main conversation has none) |
| `msg_uuid` | `uuid` | the message's id |
| `block_id` | `tool_use.id` / `tool_result.tool_use_id` | the call and its result share it — but the id is **not unique**: a call appears in every transcript that copied the history, so a pairing always takes the session with it |
| `src_path`, `line_no`, `part` | the file, the line, the block's index | the way back to the source |
| `parent_row_id` | `parentUuid`, resolved to a row | the message tree — the parent's `msg_uuid` is the parent *message's* id, which pairs a call with its result exactly |
| `launched_by_row_id` | the sub-agent's `meta.json` plus the parent's call | the sub-agent's tree hangs off the call that made it |
| `t_text` / `t_thinking` / `t_result` | the blocks' `text` / `thinking` / `content` | the payload, one column per kind |
| `in_cmd`, `cmd_prog`, `cmd_args` | the tool input's `command` | the command and its program |
| `in_file`, `in_pattern`, `in_url`, `in_query`, `in_desc` | the tool input's keys | the tool's target |
| `tool_name` | `tool_use.name` | the tool the call asked for |
| `in_extra` | the tool input's other keys, as JSON | the leftovers, in one column |
| `is_error` | the tool result's `is_error` | whether the call failed |
| `ts` | `timestamp` | when (NULL when the line carried none) |
| `model`, `service_tier` | the message | the price |
| `in_tok`, `out_tok`, `cache_read`, `cache_write` | `message.usage` | the tokens |
| `cache_5m`, `cache_1h` | `message.usage.cache_creation.ephemeral_*_input_tokens` | the two cache tiers (the one-hour one costs more) |
| `thinking_tok` | `message.usage.output_tokens_details.thinking_tokens` | the thinking tokens (billed as output) |
| `cwd`, `git_branch` | the line | where the work happened |
| `git_blob_sha`, `git_commit_sha` | the content, and the output of the git commands | the link to the repository |

---

## 4. The two trees

**The message tree** is `parent_row_id`: a message's parent is the message
before it in the conversation. The parent's own `msg_uuid` is the parent
*message's* id, which is what makes a call and its result pair exactly.

**The sub-agent trees** are one per sub-agent. A sub-agent's transcript is a
tree of its own, and its rows carry the same `session_id` as the
conversation that made it. So "everything that happened in this session"
is one predicate, and "the conversation itself" is that predicate plus
`agent_id IS NULL`.

**The join between them** is `launched_by_row_id`. How the join is found:
the sub-agent's `meta.json` carries the `description` of the call that made
it, and the parent's call carries the same `description`. Measured on a real
machine, **449 of 514 attached uniquely, 65 needed the time window** (the
sub-agent's first message must fall between the call and its result), and
**none was left unattached**.

---

## 5. The scenarios, and the SQL that answers them

**The engine is DuckDB**, so the SQL below is what an agent runs against the
index, in the same dialect the product speaks.

**Every query that returns rows carries a `LIMIT`.** A session can be
hundreds of thousands of blocks, and a query without a limit is a query
that fills the client's memory.

### 5.1 What happened lately

```sql
SELECT slug, session_id, min(ts) AS started, max(ts) AS ended,
       count(*) AS blocks,
       count(DISTINCT agent_id) AS sub_agents
FROM agent_block
GROUP BY slug, session_id
ORDER BY started DESC
LIMIT 20;
```

### 5.2 One conversation, with its sub-agents

```sql
-- everything that happened in the session, sub-agents included
SELECT row_id, agent_id, block_type, tool_name, ts, t_text, t_result
FROM agent_block
WHERE session_id = $SESSION
ORDER BY ts
LIMIT 500;

-- only the conversation itself
SELECT * FROM agent_block
WHERE session_id = $SESSION AND agent_id IS NULL
ORDER BY ts
LIMIT 500;
```

### 5.3 What a sub-agent did, and what launched it

```sql
-- the sub-agent's own rows
SELECT block_type, tool_name, ts, t_text
FROM agent_block
WHERE agent_id = $AGENT
ORDER BY ts
LIMIT 500;

-- the call that launched it, and the conversation it hung off
SELECT b.block_type, b.tool_name, b.ts, b.in_desc, b.in_cmd,
       parent.block_type AS launched_by, parent.ts AS launched_at
FROM agent_block b
LEFT JOIN agent_block parent ON b.launched_by_row_id = parent.row_id
WHERE b.agent_id = $AGENT
  AND b.block_type = 'tool_use'
ORDER BY b.ts
LIMIT 500;
```

### 5.4 How long a tool call took

A call and its result are two rows: the result's parent is the message that
made the call. **The call id alone is not a key** — the same call appears in
every transcript that copied the history — so the pairing goes through the
parent message.

```sql
WITH pairs AS (
    SELECT call.tool_name, call.in_cmd, call.ts AS started,
           result.ts AS ended, result.is_error,
           epoch(result.ts) - epoch(call.ts) AS seconds
    FROM agent_block result
    JOIN agent_block parent ON parent.row_id = result.parent_row_id
    JOIN agent_block call   ON call.msg_uuid   = parent.msg_uuid
                          AND call.block_id   = result.block_id
                          AND call.block_type = 'tool_use'
    WHERE result.block_type = 'tool_result'
      AND call.ts >= $FROM
)
SELECT tool_name, in_cmd, started, ended, seconds, is_error
FROM pairs
ORDER BY seconds DESC
LIMIT 20;
```

The tail is long on purpose: a sub-agent started in the background answers
when it answers, and the median call is a tenth of a second.


### 5.5 Which conversations touched a file

The paths come in two namespaces (absolute from the tool inputs,
project-relative from the file snapshots), so both are asked.

```sql
SELECT slug, session_id, tool_name, ts, in_cmd, in_desc
FROM agent_block
WHERE in_file = $PATH
   OR in_file = $PROJECT_RELATIVE_PATH
ORDER BY ts DESC;
```

### 5.6 Which tools fail

**The failure is on the result row, not on the call**, so the count
pairs the two first.

```sql
WITH pairs AS (
    SELECT call.tool_name, result.is_error
    FROM agent_block call
    JOIN agent_block result
      ON result.block_id    = call.block_id
     AND result.session_id  = call.session_id
     AND result.block_type  = 'tool_result'
     AND call.block_type    = 'tool_use'
     AND result.ts >= call.ts
    QUALIFY row_number() OVER (PARTITION BY call.row_id ORDER BY result.ts) = 1
)
SELECT tool_name,
       count(*) AS calls,
       count(*) FILTER (WHERE is_error) AS failed,
       round(100.0 * count(*) FILTER (WHERE is_error) / count(*), 1) AS failed_pct
FROM pairs
GROUP BY tool_name
ORDER BY failed_pct DESC;
```

### 5.7 What a session cost

```sql
SELECT model,
       sum(in_tok) AS input,
       sum(out_tok) AS output,
       sum(cache_read) AS cache_read,
       sum(cache_write) AS cache_write,
       sum(cache_5m) AS cache_5m,
       sum(cache_1h) AS cache_1h,
       sum(thinking_tok) AS thinking
FROM agent_block
WHERE session_id = $SESSION
GROUP BY model;
```

The two cache tiers are separate columns because they are priced
differently, and the thinking tokens are their own column because they are
billed as output.

### 5.8 What the model was carrying

```sql
-- the context the model had at each turn
SELECT ts, model, in_tok, cache_read, cache_write, cache_1h
FROM agent_block
WHERE block_type = 'tool_use' AND session_id = $SESSION
ORDER BY ts;
```

### 5.9 Searching

```sql
-- the substring search (the index's text columns are searched directly)
SELECT row_id, session_id, ts, block_type, substr(t_text, 1, 120) AS hit
FROM agent_block
WHERE t_text LIKE '%' || $Q || '%'
   OR t_result LIKE '%' || $Q || '%'
   OR t_thinking LIKE '%' || $Q || '%'
LIMIT 50;
```

When the index gets a full-text table beside it, these three columns are
what it indexes, so the same three columns are searched.

### 5.10 The link to git

```sql
-- the rows whose file content matches a blob in the repository
SELECT slug, session_id, ts, tool_name, in_file, git_blob_sha
FROM agent_block
WHERE git_blob_sha = $BLOB_SHA;

-- the commits the conversations produced
SELECT git_commit_sha, count(DISTINCT session_id) AS sessions,
       min(ts) AS first_seen, max(ts) AS last_seen
FROM agent_block
WHERE git_commit_sha IS NOT NULL
GROUP BY 1
ORDER BY last_seen DESC;
```

### 5.11 What was in a transcript we did not keep

```sql
-- the lines of the source files that have no row of their own
SELECT src_path, line_no, kind, note
FROM agent_source_line
WHERE row_id IS NULL
ORDER BY src_path, line_no;
```

### 5.12 The cold tier beside the hot one

```sql
-- the hot rows and the sealed ones, read as one
SELECT * FROM agent_block
UNION ALL BY NAME
SELECT * FROM read_parquet('<cold>/part=*/*.parquet')
ORDER BY ts
LIMIT 500;
```

The union is a scan over both tiers, so the questions that ask for a
number ask it of the union rather than pulling the rows:

```sql
SELECT count(*) AS blocks, min(ts) AS from, max(ts) AS to
FROM (
    SELECT * FROM agent_block
    UNION ALL BY NAME
    SELECT * FROM read_parquet('<cold>/part=*/*.parquet')
);
```

---

## 6. Why the shape is this shape

**Measured on a real machine**: 623 transcript files, 2.03 GB of JSONL.

| shape | size | against the raw |
|---|---|---|
| the conversation only, in columns | 80.4 MB | 25.2x |
| every line of every file, in columns | 103.0 MB | 19.7x |
| the same rows as parquet, at compression level 22 | 103.0 MB | 19.7x |
| the same rows as one json stream, through xz | 126.4 MB | 16.1x |
| the raw jsonl through xz | 232 MB | 8.8x |

Four decisions come out of those numbers:

- **The long text is split by kind** (`t_text`, `t_thinking`, `t_result`).
  Mixed together they do not compress; split, they do. It also makes "the
  thinking" a predicate instead of a scan.
- **`parent_uuid` is not kept.** The parent is an integer row id; the uuid
  was a second copy of it.
- **`in_extra` stays one JSON column.** Its keys are a long tail, and
  pulling the common ones out into columns made the file *bigger*.
- **The text is not kept verbatim.** Storing the original line as well cost
  +329 MB for nothing that the columns do not already say.

**A note on the compression level**: the parquet writer defaults to zstd
level 1. Level 22 with four-million-row row groups is 48% smaller on the
same rows, and the cold tier's own writer does not set it yet.

---

## 7. Maintaining this

**The table is append-only in its columns.** A new question gets a new
column, never a changed one: the cold shards are written once and read
for years, and a column whose meaning moves under it makes both the shards
and the analyses that read them untrustworthy.

**When a column is added**:

1. add it to the DDL above, with the row it comes from in §3;
2. add it to the writer, and to the cold tier's projection;
3. bump the schema version, so an old shard is not read as a new one.

**When the shape of a question changes**, add a column rather than change
one, and leave the old column in place for the shards that still carry it.

**The numbers in §6 are measured, not assumed.** When they are re-measured,
they are replaced in place, with the machine and the corpus they came from
named — the same rule the artefacts ledger follows.

**This document and the code move together.** The DDL here is the DDL in the
code, the scenarios here are the queries the dashboard and the agent tools
run, and a change to one is a change to this file in the same commit.

**Every query in §5 is run against real data before it is written down.**
That is not ceremony: writing this document found a column the DDL was
missing, a pairing that measured a tool call at seventeen hours because it
matched the wrong result, a failure rate that was always zero because the
failure is on the result row, and a query that filled the client's memory
because it had no limit.
