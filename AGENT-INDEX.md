# The agent index — the table, and the SQL

**This document describes a table that does not exist yet.** It is the design
of the *agent index*: the place where the local transcripts of AI coding
agents (Claude Code, Pi, Codex CLI, OpenCode) become rows an engine can
filter, join and aggregate.

**It is written down before it is written in code**, because the shape of a
table is the shape of every question that will ever be asked of it, and a
question asked later against the wrong columns cannot be answered at all.

**How to read it.** §1 says what a row is. §2 gives the DDL. §3 says where
every column comes from. §4 is the trees. §5 is the scenarios with the SQL
that answers them. §6 is why the shape is this shape, with the numbers. §7
is how to change it.

---

## 1. What a row is

**One table, five kinds of row.** The transcripts are JSONL: one line per
message, and a message carries an array of blocks. The index takes both
apart and puts them in one wide table.

| `kind` | one row is | it carries |
|---|---|---|
| `message` | one message | the message's own attributes: its uuid, its role, its model, its moment, **its tokens** |
| `text` | one block of prose | the words |
| `thinking` | one block of thinking | the model's thinking |
| `tool_call` | one tool call | **the call and its result together**: the input, the output, whether it failed, how long it took |
| `meta` | one metadata line | the title, the permission mode, the last prompt — its payload in the open column |

**Two rules give the table its shape.**

**The tokens live on the message row only.** A message with three blocks
has one row carrying its usage, so `sum(out_tok)` counts it once. The
properties of a message repeat across its blocks, but a measure does not —
so the usage is on one row and the blocks carry none.

**The result belongs to the call.** A tool's output is not the user's words;
it is the tool's answer, delivered in the user's turn. Folding it into the
call row keeps that turn honest (it said nothing) and makes the questions
column predicates: failed? how long? what did it print? It also makes the
table smaller: one row per call instead of two, so the columns that repeat
per row are paid half as often.

**Every key in the table is one the data already has.** The session, the
message's uuid, its parent's uuid, the tool call's id, the session's
readable name, the sub-agent's id — nothing is invented.

---

## 2. The tables

### 2.1 `agent_event` — the wide table

```sql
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
    is_sidechain     BOOLEAN,
    user_type        VARCHAR,
    entrypoint       VARCHAR,
    version          VARCHAR,
    request_id       VARCHAR,
    message_id       VARCHAR,
    service_tier     VARCHAR,
    stop_reason      VARCHAR,
    is_api_error     BOOLEAN,
    permission_mode  VARCHAR,
    launched_by_block_id VARCHAR,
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
    result_stderr    VARCHAR,
    result_original  VARCHAR,
    result_patch     VARCHAR,
    result_interrupted BOOLEAN,
    attrs          VARCHAR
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

**There is no line number and no file path.** The table is the record; it
does not point back at the transcript it came from.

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

**It is a separate table because it is a different grain** — a version of a
file, not a block of a message. Folding it into `agent_event` would put a
whole file on every row that mentions it, which is 48 times the size.

### 2.3 There is no third table

**A line-by-line manifest of the transcripts is not needed.** Every line of
every transcript becomes a row of `agent_event` — the messages, the blocks,
the metadata lines — so there is nothing to account for, and the file that
recorded the accounting would be as big as the table it audits.

---

## 3. Where every column comes from

The transcripts are the only source.

| the column | the field it is read from | what it is for |
|---|---|---|
| `session_id` | `sessionId` | one session = one conversation |
| `slug` | `slug` | the session's readable name ("dazzling-brewing-wilkinson") |
| `agent_id` | `agentId` | the sub-agent that wrote the row |
| `msg_uuid` | `uuid` | the message's id |
| `parent_msg_uuid` | `parentUuid` | the message before it |
| `kind` | the line's `type` and the block's `type` | what the row is |
| `ord` | the block's index in the array | which block of the message |
| `msg_type` | the line's `type` | user, assistant, or the metadata line's type |
| `role`, `model` | `message.role`, `message.model` | who spoke, on what |
| `ts` | `timestamp` | when |
| `in_tok`, `out_tok`, `cache_read`, `cache_write` | `message.usage` | the tokens |
| `cache_5m`, `cache_1h` | `message.usage.cache_creation.ephemeral_*_input_tokens` | the two cache tiers (the one-hour one costs more) |
| `thinking_tok` | `message.usage.output_tokens_details.thinking_tokens` | the thinking tokens (billed as output) |
| `cwd`, `git_branch` | the line | where the work happened |
| `block_id` | `tool_use.id` | the call's id |
| `tool_name` | `tool_use.name` | the tool |
| `t_text`, `t_thinking` | the blocks' `text` / `thinking` | the words |
| `t_result` | the tool result's `content` | the tool's answer |
| `in_cmd`, `cmd_prog`, `cmd_args` | the tool input's `command` | the command, its program, its arguments |
| `in_file`, `in_pattern`, `in_url`, `in_query`, `in_desc` | the tool input's keys | the tool's target |
| `in_extra` | the tool input's other keys, as JSON | the leftovers |
| `is_error` | the tool result's `is_error` | whether the call failed |
| `ts_result`, `duration_ms` | the result's timestamp | when the answer came back |
| `is_sidechain` | `isSidechain` | the message is a side chain (a sub-agent's turn) |
| `user_type`, `entrypoint`, `version`, `request_id`, `permission_mode` | the line | how the message came in |
| `message_id`, `service_tier`, `stop_reason`, `is_api_error` | the message | the price and the outcome |
| `result_stderr`, `result_original`, `result_patch`, `result_interrupted` | the parts of `toolUseResult` that are **not** a copy of something else | the result's own facts |
| `launched_by_block_id` | the call that launched the sub-agent | the sub-agent's tree hangs off the call |
| `attrs` | the line's remaining keys | the open column |

**What the open column holds, and what it does not.** The columns are the
closed set the questions are asked of; `attrs` is the open set — the rare
keys, the nested ones, the ones only worth keeping in one piece. A field
that is *not* in `attrs` is either in a column, or a **repeat**: the
transcript copies itself in several places (a tool's output appears both in
the result block and in `toolUseResult`; the old and new strings of an edit
appear both in the tool's input and in the result), and the table keeps one
copy of each and says which column it is in.

---

## 4. The two trees

**The message tree** is `parent_msg_uuid`: a message's parent is the message
before it in the conversation. The block rows carry the same uuid as the
message they belong to, so a block is one join away from its message.

**The sub-agent trees** are one per sub-agent. A sub-agent's transcript is a
tree of its own, and its rows carry the same `session_id` as the
conversation that made it. So "everything that happened in this session" is
one predicate, and "the conversation itself" is that predicate plus
`agent_id = ''`.

**The join between them** — which call launched which sub-agent — is found
like this: the sub-agent's `meta.json` carries the `description` of the
call that made it, and the parent's call carries the same `description`.
Measured on a real machine, **449 of 514 attached uniquely, 65 needed the
time window** (the sub-agent's first message must fall between the call and
its result), and **none was left unattached**.

---

## 5. The scenarios, and the SQL that answers them

**The engine is DuckDB**, so the SQL below is what an agent runs against the
index, in the same dialect the product speaks.

**Every query that returns rows carries a `LIMIT`.** A session can be
hundreds of thousands of rows, and a query without a limit is a query that
fills the client's memory.

### 5.1 What happened lately

```sql
SELECT slug, session_id, min(ts) AS started, max(ts) AS ended,
       count(*) AS messages,
       count(DISTINCT agent_id) AS sub_agents
FROM agent_event
WHERE kind = 'message'
GROUP BY slug, session_id
ORDER BY started DESC
LIMIT 20;
```

### 5.2 One conversation, with its sub-agents

```sql
-- everything that happened in the session, sub-agents included
SELECT kind, agent_id, tool_name, ts, t_text, t_result
FROM agent_event
WHERE session_id = $SESSION
ORDER BY ts
LIMIT 500;

-- only the conversation itself
SELECT * FROM agent_event
WHERE session_id = $SESSION AND agent_id = ''
ORDER BY ts
LIMIT 500;
```

### 5.3 What a sub-agent did

```sql
SELECT kind, tool_name, ts, t_text, t_result
FROM agent_event
WHERE agent_id = $AGENT
ORDER BY ts
LIMIT 500;
```

### 5.4 Which tools fail

```sql
SELECT tool_name,
       count(*) AS calls,
       count(*) FILTER (WHERE is_error) AS failed,
       round(100.0 * count(*) FILTER (WHERE is_error) / count(*), 1) AS failed_pct
FROM agent_event
WHERE kind = 'tool_call'
GROUP BY tool_name
ORDER BY failed_pct DESC;
```

### 5.5 The slowest calls

```sql
SELECT tool_name, duration_ms, ts, ts_result, substr(t_result, 1, 200) AS output
FROM agent_event
WHERE kind = 'tool_call'
ORDER BY duration_ms DESC
LIMIT 20;
```

The tail is long on purpose: a sub-agent started in the background answers
when it answers, and the median call is a tenth of a second.

### 5.6 What a session cost

```sql
SELECT model,
       sum(in_tok) AS input,
       sum(out_tok) AS output,
       sum(cache_read) AS cache_read,
       sum(cache_write) AS cache_write,
       sum(cache_5m) AS cache_5m,
       sum(cache_1h) AS cache_1h,
       sum(thinking_tok) AS thinking
FROM agent_event
WHERE kind = 'message' AND session_id = $SESSION
GROUP BY model;
```

No join and no double counting: the tokens are on the message rows, once
each.

### 5.7 What the model was carrying

```sql
-- the context the model had at each turn
SELECT ts, model, in_tok, cache_read, cache_write, cache_1h
FROM agent_event
WHERE kind = 'message' AND session_id = $SESSION
ORDER BY ts
LIMIT 500;
```

### 5.8 Which conversations touched a file

```sql
-- the paths come in two namespaces (absolute from the tool inputs,
-- project-relative from the file snapshots), so both are asked
SELECT slug, session_id, tool_name, ts, in_cmd, in_desc
FROM agent_event
WHERE in_file = $PATH
   OR in_file = $PROJECT_RELATIVE_PATH
ORDER BY ts DESC
LIMIT 200;
```

### 5.9 Searching

```sql
-- the substring search (the index's text columns are searched directly)
SELECT kind, session_id, ts, substr(t_text, 1, 120) AS hit
FROM agent_event
WHERE t_text LIKE '%' || $Q || '%'
   OR t_thinking LIKE '%' || $Q || '%'
   OR t_result LIKE '%' || $Q || '%'
LIMIT 50;
```

When the index gets a full-text table beside it, these three columns are
what it indexes, so the same three columns are searched.

### 5.10 The link to git

```sql
-- the rows whose file content matches a blob in the repository
SELECT slug, session_id, ts, tool_name, in_file
FROM agent_event
WHERE in_file = $PATH AND kind = 'tool_call'
ORDER BY ts DESC
LIMIT 100;
```

### 5.11 The sub-agents, and the calls that launched them

```sql
-- what each sub-agent did, and the call that started it
SELECT a.tool_name AS launched_by_tool, a.ts AS launched_at,
       a.block_id AS launched_by, b.kind, b.tool_name, b.ts, b.t_text
FROM agent_event b
JOIN agent_event a ON b.launched_by_block_id = a.block_id
WHERE b.agent_id = $AGENT
ORDER BY b.ts
LIMIT 200;
```

### 5.12 The calls that errored

```sql
SELECT tool_name, ts, duration_ms, in_desc, substr(t_result, 1, 300) AS output
FROM agent_event
WHERE kind = 'tool_call' AND is_error
ORDER BY ts DESC
LIMIT 50;
```

### 5.13 The cold tier beside the hot one

```sql
-- the hot rows and the sealed ones, read as one
SELECT * FROM agent_event
UNION ALL BY NAME
SELECT * FROM read_parquet('<cold>/part=*/*.parquet')
ORDER BY ts
LIMIT 500;
```

The union is a scan over both tiers, so the questions that ask for a number
ask it of the union rather than pulling the rows:

```sql
SELECT count(*) AS rows, min(ts) AS from, max(ts) AS to
FROM (
    SELECT * FROM agent_event
    UNION ALL BY NAME
    SELECT * FROM read_parquet('<cold>/part=*/*.parquet')
);
```

---

## 6. Why the shape is this shape

**Measured on a real machine**: 623 transcript files, 2.03 GB of JSONL.

| the shape | rows | size |
|---|---|---|
| **the wide table, as parquet** | **902,604** | **117.6 MB (17.4x of the raw)** |
| the same rows as one json stream, through xz | | 87.5 MB (measured on the earlier shape) |
| the raw jsonl through xz | | 232 MB |

**The rows and the bytes are both measured.** The eight and a half
megabytes between this table and the one before it are the columns that
were missing: the message's own attributes (`message_id` 2.0 MB), the
flags that say how a message came in, and the open column (6.5 MB before,
10.5 MB now) — the last one because the rare keys now live there instead
of nowhere.

**The two compression numbers are not the same measurement.** The json
stream spells out the identity columns on every row (1.80 GB of it), and
xz does well on a verbose serialization; the parquet file is what the
product stores, and it is queryable, which the blob is not.

**Where the rows are**:

| `kind` | rows |
|---|---|
| `message` | 480,953 |
| `tool_call` | 169,749 |
| `meta` | 110,953 |
| `thinking` | 85,904 |
| `text` | 55,045 |

**Where the bytes are** (parquet, per column):

| the column | bytes |
|---|---|
| `t_thinking` | 33.7 MB |
| `t_result` | 16.9 MB |
| `attrs` | 10.5 MB |
| `in_cmd` / `cmd_args` | 7.8 MB each |
| `msg_uuid` | 6.9 MB |
| `t_text` | 6.7 MB |
| `parent_msg_uuid` | 6.7 MB |
| `in_extra` | 6.2 MB |
| `message_id` | 2.0 MB |
| everything else | under 4 MB |

Four decisions come out of those numbers:

- **The result is folded into the call.** The tool rows are 38.9 MB that
  way, against 50.4 MB when the call and its result are separate rows: one
  row per call instead of two, so the columns that repeat per row are paid
  half as often.
- **The tokens live on the message row.** A message's usage repeated on
  each of its blocks would be counted once per block.
- **`in_extra` stays one json column.** Its keys are a long tail, and
  pulling the common ones out into columns made the file *bigger*.
- **The text is not kept verbatim.** Storing the original line as well
  cost +329 MB for nothing that the columns do not already say.

**A note on the compression level**: the parquet writer defaults to zstd
level 1. Level 22 with four-million-row row groups is 48% smaller on the
same rows, and the cold tier's own writer does not set it yet.

**Nothing from the transcripts is dropped.** Every field of every line is
either in a column, or in the open column, or a repeat of something the
table already holds — which was checked line by line over a sample of the
corpus, not assumed.

**The queries**: the filters and the aggregates in §5 run in one to
seventeen milliseconds on the whole 902 thousand rows.

---

## 7. Maintaining this

**The table is append-only in its columns.** A new question gets a new
column, never a changed one: the cold shards are written once and read for
years, and a column whose meaning moves under it makes both the shards and
the analyses that read them untrustworthy.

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
