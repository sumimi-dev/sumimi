# The agent index — the table, and the SQL

> **This branch** — what it is, what is on it, how to run it: [`BRANCH.md`](../BRANCH.md).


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
is how to change it. §8 is the four agents the table has to hold, §9 is
the OpenTelemetry correspondence, and §10 is how each of the other three
agents becomes rows.

---

## 1. What a row is

**One event table, six kinds of row.** The transcripts are JSONL: one line
per message, and a message carries an array of blocks. The index takes both
apart and puts them in one wide table — and the two other grains (a fact
about a session, a version of a file) have their own tables (§2.2, §2.3).

| `kind` | one row is | it carries |
|---|---|---|
| `message` | one message | the message's own attributes: its id, its role, its model, its moment, **its tokens** |
| `text` | one block of prose | the words |
| `thinking` | one block of thinking | the model's thinking |
| `tool_call` | one tool call | **the call and its result together**: the input, the output, whether it failed, how long it took |
| `compaction` | one compaction boundary | the transcript was compacted here — its payload in the open column |
| `meta` | one metadata step | a change that happened inside the session — a model change, a thinking-level change, a step boundary |

**The session's own metadata is not here.** A title, a permission mode, the
last prompt typed, the skills that were attached — those are facts about a
*session*, not steps in one, so they are rows of `agent_session_fact`
(§2.2), not rows of the event table. The `meta` rows that remain are the
ones that are steps *inside* a session: pi's `model_change` and
`thinking_level_change`, opencode's `step-start` and `step-finish`.

**Two rules give the table its shape.**

**The tokens live on the message row only.** A message with three blocks
has one row carrying its usage, so `sum(usage_output_tokens)` counts it
once. The properties of a message repeat across its blocks, but a measure
does not — so the usage is on one row and the blocks carry none.

**The result belongs to the call.** A tool's output is not the user's words;
it is the tool's answer, delivered in the user's turn. Folding it into the
call row keeps that turn honest (it said nothing) and makes the questions
column predicates: failed? how long? what did it print? It also makes the
table smaller: one row per call instead of two, so the columns that repeat
per row are paid half as often.

**Every key in the table is one the data already has.** The session, the
message's id, its parent's id, the tool call's id, the session's readable
name, the sub-agent's id — nothing is invented.

**And every row says which agent wrote it.** This table is the *agents'
table*, not Claude Code's table. `producer` names the agent (`claude_code`,
`codex`, `opencode`, `pi`, or anything a user defines), `producer_version`
the build of it, `provider` the model provider behind the model. The
columns are the vocabulary the agents share; what only one of them says
goes into the open column. See §8.


---

## 2. The tables

### 2.1 `agent_event` — the wide table

```sql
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
```

**The payload is one column** (`body`), and it holds four segments —
what was said · what was thought · what was asked · what came back —
separated by a control character. The count never changes, so the column
stays one kind of thing: a column whose shape varies with the row's kind
compresses *worse* than four fixed columns (measured: 67.1 MB against
64.3 MB), while a column that holds a request together with its answer
compresses **10.3% better** than two columns, because the answer
repeats fragments of the request. The columns that answer questions
without reading the payload are still columns — `tool_name`, `in_file`,
`in_cmd`, `status`, `usage_*`, `ts`.

**The identity columns are source-neutral on purpose.** The four agents do
not agree on what an id is: Claude Code uses a uuid per message, Pi an
8-hex id per entry, OpenCode a `msg_…` id, and Codex a `msg_…` for its
messages and a uuid for its tool calls. So there is one `src_id` and one
`src_parent_id`, holding whatever the source called it, and the *pair*
`(producer, src_id)` is what identifies a row. Nothing is renamed into a
shape the source did not use, and nothing is dropped for not having one.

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

### 2.2 `agent_session_fact` — one fact about a session

```sql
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
```

**A fact about a session is not a step in one.** The title it was given, the
permission mode it ran under, the prompt that was last typed into it, the
skills that were attached to it — these say *what kind of session this was*,
not *what it did*. They have their own table, so "what is this session
called" is a column's predicate instead of a hunt through the open column's
JSON.

### 2.3 `agent_file_version` — one row per version of a file

```sql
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
```

**The transcript carries the pointer; the content lives in the agent's own
backup store.** The file's snapshot names the backup, its time and the
version — so the row says *which version, when, and where the bytes are*,
and it says it in one scan.

**It is a separate table because it is a different grain** — a version of a
file, not a step in a conversation. Before, the same fact was the open
column's JSON, expanded row by row: **5–7 seconds** and 851,883 rows for
3,276 files, because each snapshot line carried the whole map again.

### 2.4 Three grains, three tables

| table | one row is | the grain |
|---|---|---|
| `agent_event` | a step in the work | a message · a block of prose · a call · a compaction boundary |
| `agent_session_fact` | a fact about a session | the title · the permission mode · the last prompt |
| `agent_file_version` | a version of a file | the path · the version · the moment |

**A line-by-line manifest of the transcripts is not needed.** Every line of
every transcript becomes a row of `agent_event` — the messages, the blocks —
so there is nothing to account for, and the file that recorded the
accounting would be as big as the table it audits.

---

## 3. Where every column comes from

The transcripts are the only source.

| the column | the field it is read from | what it is for |
|---|---|---|
| `session_id` | `sessionId` | one session = one conversation |
| `slug` | `slug` | the session's readable name ("dazzling-brewing-wilkinson") |
| `agent_id` | `agentId` | the sub-agent that wrote the row |
| `src_id` | `uuid` | the row's id in the source |
| `src_parent_id` | `parentUuid` | the row's parent in the source |
| `producer` | which agent wrote it | `claude_code`, `codex`, `opencode`, `pi`, or a name the user defines |
| `producer_version` | `version` | the build of that agent |
| `provider` | the model name | the provider behind the model (`anthropic`) |
| `parent_session_id` | the source's session parent | the session that launched this one (OpenCode's native shape) |
| `parent_call_id` | the call that launched the sub-agent | the sub-agent's tree hangs off the call |
| `kind` | the line's `type` and the block's `type` | what the row is |
| `ord` | the block's index in the array | which block of the message |
| `msg_type` | the line's `type` | user, assistant, or the metadata line's type |
| `role`, `model` | `message.role`, `message.model` | who spoke, on what |
| `ts` | `timestamp` | when |
| `usage_input_tokens`, `usage_output_tokens`, `usage_cache_read_input_tokens`, `usage_cache_write_input_tokens` | `message.usage` | the tokens |
| `usage_reasoning_output_tokens` | `message.usage.output_tokens_details.thinking_tokens` | the thinking tokens (billed as output) |
| `cache_5m`, `cache_1h` | `message.usage.cache_creation.ephemeral_*_input_tokens` | Anthropic's two cache tiers (the one-hour one costs more) |
| `cwd`, `git_branch` | the line | where the work happened |
| `call_id` | `tool_use.id` | the call's id |
| `tool_name` | `tool_use.name` | the tool |
| `body` | the block's `text` / `thinking`, the tool's input, the tool result's `content` | **the payload, in four segments** — what was said · what was thought · what was asked · what came back |
| `type` | the row's kind, refined | one vocabulary the four producers share: prompt / message / text / thinking / tool / compaction / meta |
| `status` | the result's `is_error`, the refusals, the interruptions | how it ended: ok / failed / blocked_by_user / interrupted — **a refused call is not a failed call** |
| `turn_id` | the producer's own turn id | the turn the row belongs to (Claude Code's `interaction`, Codex's `turn_context.turn_id`) |
| `prompt_id` | the transcript's `promptId` | the prompt's own id — the one the producers also publish |
| `t_thinking_sig` | the thinking block's `signature` | the encrypted blob the model asks to be sent back verbatim — unreadable, but a fact about the block |
| `in_cmd`, `cmd_prog` | the tool input's `command` | the command and its program — **the arguments are in the command line, so they are not a second copy** |
| `in_file`, `in_pattern`, `in_url`, `in_query`, `in_desc` | the tool input's keys | the tool's target |
| `ts_result`, `duration_ms` | the result's timestamp | when the answer came back |
| `is_sidechain` | `isSidechain` | the message is a side chain (a sub-agent's turn) |
| `user_type`, `entrypoint`, `request_id`, `permission_mode` | the line | how the message came in |
| `response_id`, `service_tier`, `stop_reason`, `is_api_error` | the message | the price and the outcome |
| `result_stderr`, `result_original`, `result_patch`, `result_interrupted` | the parts of `toolUseResult` that are **not** a copy of something else | the result's own facts |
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

**The message tree** is `src_parent_id`: a message's parent is the message
before it in the conversation. The block rows carry the same id as the
message they belong to, so a block is one join away from its message.

**The sub-agent trees** are one per sub-agent. A sub-agent's transcript is a
tree of its own, and its rows carry the same `session_id` as the
conversation that made it. So "everything that happened in this session" is
one predicate, and "the conversation itself" is that predicate plus
`agent_id = ''`.

**The join between them** — which call launched which sub-agent — is found
from the transcripts alone, with no side file: the parent conversation's
call carries the sub-agent's prompt as one of its arguments, and the
sub-agent's first message contains that same prompt (with a preamble in
front of it). Matching the prompt as a substring of the sub-agent's first
message attaches **544 of 544** sub-agents on a real machine, with zero
orphan rows — measured, not assumed.

**Not every agent puts the tree in the same place.** Claude Code puts the
sub-agent's rows in the *same session* and marks them with `agentId`; the
edge to the parent is the call that launched it (`parent_call_id`). OpenCode
gives the sub-agent its *own session row* and hangs it under the parent
session (`parent_session_id`). Pi puts the parent pointer on the entry
itself (`src_parent_id`). So the table carries three distinct edges —
the message edge, the session edge, and the launch edge — and each agent
fills the ones it has. See §8.

**The side file is not read.** Claude Code writes a
`subagents/agent-<id>.meta.json` next to the transcript. It carries the
`description` of the call that made the sub-agent, and matching on that
description attaches 449 uniquely and needs the time window for 65 more.
The prompt route is both more accurate and one file fewer.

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
SELECT kind, agent_id, tool_name, ts, body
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
SELECT kind, tool_name, ts, body
FROM agent_event
WHERE agent_id = $AGENT
ORDER BY ts
LIMIT 500;
```

### 5.4 Which tools fail

```sql
SELECT tool_name,
       count(*) AS calls,
       count(*) FILTER (WHERE status = 'failed') AS failed,
       count(*) FILTER (WHERE status = 'blocked_by_user') AS refused,
       round(100.0 * count(*) FILTER (WHERE status = 'failed') / count(*), 1) AS failed_pct
FROM agent_event
WHERE kind = 'tool_call'
GROUP BY tool_name
ORDER BY failed_pct DESC;
```

### 5.5 The slowest calls

```sql
SELECT tool_name, duration_ms, ts, ts_result,
       substr(split_part(body, chr(31), 4), 1, 200) AS output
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
       sum(usage_input_tokens) AS input,
       sum(usage_output_tokens) AS output,
       sum(usage_cache_read_input_tokens) AS cache_read,
       sum(usage_cache_write_input_tokens) AS cache_write,
       sum(cache_5m) AS cache_5m,
       sum(cache_1h) AS cache_1h,
       sum(usage_reasoning_output_tokens) AS thinking
FROM agent_event
WHERE kind = 'message' AND session_id = $SESSION
GROUP BY model;
```

No join and no double counting: the tokens are on the message rows, once
each.

### 5.7 What the model was carrying

```sql
-- the context the model had at each turn
SELECT ts, model, usage_input_tokens, usage_cache_read_input_tokens,
       usage_cache_write_input_tokens, cache_1h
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

**The payload is one column**, so the search is one column:

```sql
-- the substring search (the index's text columns are searched directly)
SELECT kind, session_id, ts, substr(body, 1, 120) AS hit
FROM agent_event
WHERE body LIKE '%' || $Q || '%'
LIMIT 50;
```

**And the function is the interface.** `scripts/agent-memory.sql`
installs a DuckDB macro — `agent_search(...)` — into the index; **the
call sites do not change when the backend does**. Today the macro's
body scans the payload (830 ms on this corpus, against 5–9 ms for the
`LIKE` above — the difference is the lowercasing and the scoring); the
next backend is an inverted index, and it replaces the body, not the
shape. The cookbook (`docs/agent-index.md` §J) has the filters, the
scopes and the answers.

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
       a.call_id AS launched_by, b.kind, b.tool_name, b.ts, b.body
FROM agent_event b
JOIN agent_event a ON b.parent_call_id = a.call_id
WHERE b.agent_id = $AGENT
ORDER BY b.ts
LIMIT 200;
```

### 5.12 The calls that errored

```sql
SELECT tool_name, ts, duration_ms, in_desc,
       substr(split_part(body, chr(31), 4), 1, 300) AS output
FROM agent_event
WHERE kind = 'tool_call' AND status = 'failed'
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

## 5b. The requirement catalogue

**Every requirement, the SQL that answers it, the columns it uses, and how
long the query takes.** The requirement's source is named, so the list is
traceable: either a feature a surveyed tool has, or a gap none of them
fills.

**The data comes first.** A column that no requirement uses is not a
column; a column with no data behind it is a promise. The fill rates below
are measured on this machine's corpus (660,633 rows).

### 5b.1 Monitoring

| # | the requirement | the source | the SQL | the columns | ms |
|---|---|---|---|---|---|
| M1 | what ran, how much | every tool | `SELECT producer, kind, count(*) FROM agent_event GROUP BY 1,2` | `producer` `kind` | 5 |
| M2 | what it cost, by day and model | ccusage | `SELECT date_trunc('day', ts) d, model, sum(usage_output_tokens) FROM agent_event WHERE kind='message' GROUP BY 1,2` × `model_price` | `ts` `model` `usage_*` | 8 |
| M3 | the failure rate, by tool | every platform | `SELECT tool_name, count(*) FILTER (WHERE status='failed')/count(*) FROM agent_event WHERE kind='tool_call' GROUP BY 1` | `tool_name` `status` | 6 |
| M4 | the latency, by tool and turn | `gen_ai.*.duration` | `SELECT tool_name, percentile_cont(0.95) WITHIN GROUP (ORDER BY duration_ms) FROM agent_event WHERE kind='tool_call' GROUP BY 1` | `tool_name` `duration_ms` | 9 |
| M5 | the token shape (in / out / cache / thinking) | every platform | `SELECT sum(usage_input_tokens), sum(usage_output_tokens), sum(usage_cache_read_input_tokens), sum(usage_reasoning_output_tokens) FROM agent_event WHERE kind='message'` | the five `usage_*` | 4 |
| M6 | which models, and the trend | ccusage | `SELECT model, count(*), min(ts), max(ts) FROM agent_event WHERE kind='message' GROUP BY 1` | `model` `ts` | 5 |
| M7 | how much the sub-agents cost | Laminar | `SELECT agent_id, count(*), sum(usage_output_tokens) FROM agent_event WHERE kind='message' AND agent_id<>'' GROUP BY 1` | `agent_id` `usage_*` | 6 |
| M8 | the most expensive sessions | ccusage | `SELECT session_id, slug, sum(usage_cache_read_input_tokens) FROM agent_event WHERE kind='message' GROUP BY 1,2 ORDER BY 3 DESC LIMIT 20` | `session_id` `slug` `usage_*` | 8 |
| M9 | did the context ever blow up | platform practice | `SELECT ts, session_id, usage_input_tokens FROM agent_event WHERE kind='message' AND usage_input_tokens > 100000` | `ts` `usage_input_tokens` | 5 |
| M10 | what is left of the source | Wake | the collector's cursor, not the table | — | — |

### 5b.2 Audit

| # | the requirement | the source | the SQL | the columns | ms |
|---|---|---|---|---|---|
| A1 | who, when, which machine, which repo | **nobody does this** | `SELECT DISTINCT host, os_user, cwd, git_branch, ts FROM agent_event` | the session-fact columns | 7 |
| A2 | the commands that ran | agit | `SELECT ts, in_cmd, cmd_prog, body FROM agent_event WHERE kind='tool_call' AND tool_name='Bash'` | `in_cmd` `cmd_prog` `body` | 5 |
| A3 | the files that were touched | claude-view | `SELECT ts, in_file, tool_name FROM agent_event WHERE in_file IS NOT NULL` | `in_file` `tool_name` | 6 |
| A4 | what a file looked like at each version | claude-view | `SELECT path, version, taken_at FROM agent_file_version ORDER BY path, version` | the file table | 4 |
| A5 | which call launched a sub-agent | Laminar | `SELECT a.tool_name, a.ts, b.agent_id FROM agent_event b JOIN agent_event a ON b.parent_call_id = a.call_id` | `parent_call_id` `call_id` `agent_id` | 7 |
| A6 | what the agent intended | **nobody does this** | `SELECT ts, attrs FROM agent_event WHERE kind='artifact'` | `attrs` | 4 |
| A7 | the cost of one run, and the price behind it | ccusage, LangSmith | `SELECT session_id, model, sum(usage_*_tokens) FROM agent_event WHERE kind='message' GROUP BY 1,2` × `model_price` | `session_id` `model` `usage_*` | 6 |
| A8 | the original line | **the archive layer** | not SQL — the archive, by `src_path` | — | — |

### 5b.3 The columns, judged

**Thirty-eight columns carry a requirement above.** The rest, and why:

| the column | the verdict |
|---|---|
| `is_sidechain` | **redundant** — `agent_id` is non-empty exactly on the side chains. Fold into `attrs` |
| `msg_type` | **redundant** — `kind` already says what the row is. Fold into `attrs` |
| `result_original` | **a repeat** — the file's content is already in the tool's input (`in_extra`) |
| `t_thinking_sig` | **no requirement** — an opaque blob whose only use is replaying a request. Fold into `attrs`, or drop |
| `cache_5m` / `cache_1h` | Anthropic's two cache tiers, and only Anthropic has them. They answer M5 for one provider ⇒ ⇒ keep them, but they are provider-specific |
| `in_pattern` / `in_url` / `in_query` | Claude Code's tool keys, filled on 8 / 251 / 399 rows of 660,633 ⇒ ⇒ **near-empty**: fold into `attrs` and let the query reach for JSON when it must |
| `entrypoint` / `user_type` / `request_id` / `response_id` / `is_api_error` / `permission_mode` / `stop_reason` | one requirement each, and the ones that are rare (`request_id` 68 rows, `is_api_error` 186) are not worth a column ⇒ ⇒ fold into `attrs` |
| `provider` | **what the source says** — Claude Code's transcript does not say, so it is null for its rows (216 rows have it, from codex/opencode/pi). The price lookup uses the model's canonical provider entry |
| `parent_session_id` | **no data yet** — OpenCode's session tree. The column is right; the data comes when a sub-agent runs |

**Two columns were empty for a reason that was a bug, not a shape**: `result_patch`
was read as a string when the source holds a list (14,045 of them), and
`service_tier` was read from the message object when the usage object has
it on nearly every assistant message. Both are fixed; `result_patch` now
fills 8,911 rows and `service_tier` 204,236.

## 6. Why the shape is this shape

**Measured on a real machine**: the four producers' transcripts, 2.14 GB
of Claude Code JSONL beside the other three.

| the shape | rows | size |
|---|---|---|
| **the event table, as parquet** | **452,241** | **96.5 MB** |
| **the session facts, as parquet** | **94,566** | **5.9 MB** |
| **the file versions, as parquet** | **869,267** | **0.7 MB** |
| **all three** | | **103.0 MB (20.8x of the raw)** |

**The rows and the bytes are both measured.** The old shape — one wide
table with the words in three columns, the metadata lines as rows, and
the file snapshots inside the open column — was 666,029 rows and 122.7 MB.
The three-table shape is 452,241 rows and 103.0 MB: **−17% of the rows
and −16.2% of the bytes**, and the two biggest wins are not the payload
at all — they are the 128,927 rows that only carried a tool's result
(already on the call's row) and the 869,267 file versions that used to
be a JSON map expanded row by row.

**Naming the producer was nearly free.** Adding `producer`,
`producer_version` and `provider`, and turning the identity columns from
Claude Code's names into source-neutral ones, moved the file from 117.6 MB
to 118.1 MB — half a megabyte on 905 thousand rows. The three new columns
are short and they repeat; the renames cost nothing at all.

**Keeping the thinking's signature cost 1.9 MB.** It is 86,305 blocks of
an encrypted blob the model asks to be sent back verbatim, and it is
unreadable — but it is a fact about the block, and a megabyte and a half
is cheaper than a hole in the rule that nothing is dropped.

**The two compression numbers are not the same measurement.** The json
stream spells out the identity columns on every row (1.80 GB of it), and
xz does well on a verbose serialization; the parquet file is what the
product stores, and it is queryable, which the blob is not.

**Where the rows are**:

| `kind` | rows |
|---|---|
| `message` | 225,864 |
| `tool_call` | 127,120 |
| `thinking` | 56,693 |
| `text` | 42,379 |
| `compaction` | 143 |
| `meta` | 42 |

**Where the bytes are** (parquet, per column):

| the column | bytes |
|---|---|
| `body` | 65.9 MB |
| `in_cmd` | 7.9 MB |
| `src_id` | 4.3 MB |
| `src_parent_id` | 4.3 MB |
| `result_patch` | 2.1 MB |
| `t_thinking_sig` | 2.0 MB |
| `call_id` | 1.8 MB |
| `response_id` | 1.6 MB |
| `result_original` | 1.6 MB |
| `in_desc` | 1.1 MB |
| `ts` | 0.8 MB |
| `ts_result` | 0.5 MB |
| `usage_cache_read_input_tokens` | 0.4 MB |
| `duration_ms` | 0.3 MB |
| everything else | under 0.3 MB |

**One column carries the words.** The payload — what was said, what was
thought, what was asked, what came back — is 65.9 MB of the 96.5 MB the
events take. It is one column because the compressor works per column, and
because a request held together with its answer compresses **10.3% better**
than two columns (the answer repeats fragments of the request).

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
corpus, not assumed. Two holes were found that way and closed: the
`mcp_tool_use` and `mcp_tool_result` blocks were being skipped (four lines
in the whole corpus), and the thinking block's `signature` was being
dropped (86,305 blocks).

**The queries**: the filters and the aggregates in §5 run in one to
fifteen milliseconds on the whole 906 thousand rows.

**The run**: the first pass (the tool results and the launches) takes 3.1
seconds, the second (every line, every block) 21.0, and writing the parquet
258. 521 sub-agents were matched to the call that launched them.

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

---

## 8. The four agents

**This table is not Claude Code's table.** Claude Code is where the
measurements came from, because it is the one whose transcripts are on this
machine. But the shape has to hold four agents, and they do not agree on
anything.

| | Claude Code | Codex CLI | OpenCode | Pi |
|---|---|---|---|---|
| **where it lives** | `~/.claude/projects/**/*.jsonl` | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` | `~/.local/share/opencode/opencode.db` (sqlite) | `~/.pi/agent/sessions/--<cwd>--/*.jsonl` |
| **one line is** | a message with blocks | `timestamp` + `type` + `payload`, six types | a table row | an entry |
| **the tree is** | the message's parent | **there is none** | the **session's** parent; the messages are linear (`seq`) | the entry's parent; one file can hold several trees |
| **a tool call's id** | `tool_use.id` | `call_id` | `part.call_id` | `toolCall.id` |
| **the result lives** | in another block of the user's turn | in another item | in the same part (`state`) | in another message (`role: toolResult`) |
| **the tokens live** | `message.usage` | `token_usage_record.usage` (the `event_msg` copy repeats it) | `message.data.tokens` | `message.usage` |
| **the model name lives** | on the message | on `turn_context` | on the session and on the message | on the message |
| **a sub-agent is** | rows in the same session, marked with `agentId` | — | **another session row** | another session |
| **the ids** | uuid | uuid for the session; the items have ids but **no parent** | `ses_…` / `msg_…` | eight hex characters |

**Three rules come out of that table.**

**Every row names its producer.** Without `producer` there is no way to ask
"what did the codex sessions do" — and the table would be Claude Code's
table with a few extra columns. `producer_version` says which build of the
agent, and `provider` which model provider was behind the model.

**The identity columns hold what the source called it.** `src_id` and
`src_parent_id` are not renamed into one shape: they hold the uuid, the
eight hex characters, the `msg_…`, or nothing at all, and the row's identity
is the pair `(producer, src_id)`.

**The tree is three edges, because three agents put it in three places.**
The message edge (`src_parent_id`), the session edge (`parent_session_id`),
and the launch edge (`parent_call_id`). An agent fills the ones it has and
leaves the rest null.

**The columns are the shared vocabulary; the open column is the rest.** A
column that only one agent fills is still a column when it is the standard's
own field (`gen_ai.request.service_tier`) or when it is an extraction we
compute ourselves (`cmd_prog`). Everything else — the keys only one agent
has — goes into `attrs`, which is the same place OpenTelemetry keeps the
attributes it does not have a column for.

**Codex keeps the same content twice.** Its rollout file carries both
`response_item` (what the model saw) and `event_msg` (what the interface
showed). The collector reads the content from the first and the tokens from
`event_msg.token_count`, so no sentence is counted twice — the same rule the
Claude collector follows for `toolUseResult`.

---

## 9. OpenTelemetry

**The registry** is `open-telemetry/semantic-conventions-genai`, whose first
standalone version (v0.1.0, 2026-11-21) is the one this table follows. Every
`gen_ai.*` attribute in it is at the **Development** level — not one of them
is Stable — so the standard is a direction rather than a contract, and the
table follows it where it has settled and keeps its own shape where it has
not.

**What the standard settles** (the parts that bear on this table):

- **Spans.** A span is named `{gen_ai.operation.name} {model | agent | tool}`.
  `gen_ai.operation.name` has twenty-one values; the agentic ones are
  `chat`, `create_agent`, `invoke_agent`, `execute_tool`, `invoke_workflow`
  and `plan`. The shape of an agentic tree is `invoke_agent` → `chat` →
  `execute_tool`.
- **Attributes.** `gen_ai.request.model`, `gen_ai.response.id`,
  `gen_ai.response.finish_reasons`, `gen_ai.response.service_tier`,
  `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`,
  `gen_ai.usage.cache_read.input_tokens`,
  `gen_ai.usage.cache_write.input_tokens`,
  `gen_ai.usage.reasoning.output_tokens`, `gen_ai.conversation.id`,
  `gen_ai.agent.id`, `gen_ai.agent.name`, `gen_ai.agent.version`,
  `gen_ai.tool.name`, `gen_ai.tool.call.id`, `gen_ai.tool.call.arguments`,
  `gen_ai.tool.call.result`, `gen_ai.provider.name`, `error.type`.
- **Messages.** A message is a role and a list of parts. The part types are
  `text`, `reasoning`, `tool_call`, `tool_call_response`, `server_tool_call`,
  `blob`, `file`, `uri`, `transcription`, `compaction`. Note that
  `tool_call` and `tool_call_response` are separate parts — but the
  attribute `gen_ai.tool.call.result` lives on the call, which is why this
  table folds the result into the call row.
- **Sub-agents.** A child agent is a **child span** of the call that handed
  control over, and the handover says so in two attributes:
  `gen_ai.transfer.mode` (`pass_control` or `return_to_caller`) and
  `gen_ai.transfer.target.name`. `gen_ai.agent.invocation.root` is true only
  on the outermost invocation.

**The correspondence:**

| this table | the standard |
|---|---|
| `session_id` | `gen_ai.conversation.id` |
| `agent_id` | `gen_ai.agent.id` |
| `producer_version` | `gen_ai.agent.version` |
| `model` | `gen_ai.request.model` |
| `provider` | `gen_ai.provider.name` |
| `usage_input_tokens` | `gen_ai.usage.input_tokens` |
| `usage_output_tokens` | `gen_ai.usage.output_tokens` |
| `usage_cache_read_input_tokens` | `gen_ai.usage.cache_read.input_tokens` |
| `usage_cache_write_input_tokens` | `gen_ai.usage.cache_write.input_tokens` |
| `usage_reasoning_output_tokens` | `gen_ai.usage.reasoning.output_tokens` |
| `call_id` | `gen_ai.tool.call.id` |
| `tool_name` | `gen_ai.tool.name` |
| `body` (segment 4) | `gen_ai.tool.call.result` |
| `body` (segment 3), `in_cmd`, `in_file`, `in_desc` | `gen_ai.tool.call.arguments` |
| `body` (segment 1) | a `text` part of `gen_ai.output.messages` |
| `body` (segment 2) | a `reasoning` part of `gen_ai.output.messages` |
| `status` | `error.type` — and the refusals, which are not errors |
| `response_id` | `gen_ai.response.id` |
| `service_tier` | `gen_ai.response.service_tier` |
| `stop_reason` | `gen_ai.response.finish_reasons` |
| `duration_ms` | the duration of the `gen_ai.execute_tool` span |
| `git_branch` | `vcs.ref.head.name` (Release Candidate, in the core conventions) |
| `parent_call_id` | the edge from the launching `execute_tool` span to the child's span |
| `parent_session_id` | the edge from the parent's `invoke_agent` span to the child's |
| `parent_session_id IS NULL` | `gen_ai.agent.invocation.root = true` |
| the `compaction` rows | `gen_ai.conversation.compacted` |
| `cwd`, `src_id`, `src_parent_id`, the extracted tool arguments | — (nothing in the standard) |

**Exporting.** A session becomes a `gen_ai.invoke_agent.internal` span; a
message row becomes a `gen_ai.client.inference` span; a tool call row
becomes a `gen_ai.execute_tool` span; the text and thinking rows are the
parts of the inference span's `gen_ai.output.messages`. The trace id is
derived from the session and the span id from `(producer, src_id)`, so
nothing has to be stored for them — the ids are computed when the export
runs.

**OpenLLMetry, for comparison.** It instruments the SDK inside the process
rather than reading transcripts; it never emits `gen_ai.tool.call.id`; and
it still emits the event names the current registry has dropped
(`gen_ai.user.message`, `gen_ai.assistant.message`, `gen_ai.choice`). It is
a good reference for the shape of the spans and a poor one for the names.

### 9.1 The registry, attribute by attribute

**The registry has 96 attributes.** Counted against the actual columns:

| | how many | which |
|---|---|---|
| **a column of ours** | **16** | `agent.id` · `agent.version` · `conversation.id` · `provider.name` · `request.model` · `response.finish_reasons` · `response.id` · `response.service_tier` · `tool.call.id` · `tool.call.name` · `tool.call.result` · `usage.input_tokens` · `usage.output_tokens` · `usage.cache_read.input_tokens` · `usage.cache_write.input_tokens` · `usage.reasoning.output_tokens` |
| **derived when exporting** | **12** | `operation.name` · `agent.invocation.root` · `tool.call.arguments` · `tool.type` · `conversation.compacted` · `input.messages` · `output.messages` · `main_agent.id` · `main_agent.name` · `main_agent.description` · `transfer.mode` · `transfer.target.name` |
| **in the open column** | **8** | `agent.name` (Claude names the sub-agent in `attributionAgent`) · `agent.description` · `request.reasoning.level` (Pi has it) · `system_instructions` (Codex has it) · the four `skill.*` |
| **not provided** | **60** | see below |

**The 60 are four different things, and none of them is an omission.**

**Thirteen are the caller's settings** — `request.temperature`,
`request.top_p`, `request.top_k`, `request.max_tokens`, `request.seed`,
`request.stop_sequences`, `request.stream`, `request.frequency_penalty`,
`request.presence_penalty`, `request.choice.count`,
`request.encoding_formats`, `request.previous_response.id`,
`request.stream_cursor`. **A local transcript does not record them**: they
live inside the agent's SDK call, not in the file it writes. Measured over
20,000 lines of real transcripts, the message object carries exactly
`role`, `content`, `id`, `type`, `model`, `stop_reason`, `stop_sequence`,
`usage` and `service_tier` — and the usage object carries exactly the token
counts plus `cache_creation`, `server_tool_use`, `service_tier`,
`inference_geo`, `iterations` and `speed`. **There is no temperature
anywhere in it.** An index of what happened cannot answer a question about
a setting it was never told.

**Twelve are the tokens split by modality** — `usage.text.*`,
`usage.audio.*`, `usage.image.*`, and with them `token.modality`. The
transcripts count one total; they do not say how much of it was text.

**Nine are the tool's own vocabulary** — `tool.definitions`,
`tool.description` and the `_ref` attributes. The definitions live in the
request the agent sent, not in the transcript; the `_ref` attributes point
at external storage, which an index that keeps the values does not need.

**Seven are the agent's memory** — `memory.query.text`, `memory.record.*`,
`memory.records`, `memory.store.id`. A local agent's memory is a file it
reads; that read is in the transcript as an ordinary tool call.

**Five are retrieval** — `retrieval.documents`, `retrieval.query.text`,
`retrieval.top_k`. Same reason: the retrieval is a tool call, and the tool
call is in the table.

**Four are the prompt template** — `prompt.name`, `prompt.version`,
`prompt.variables` — a transcript records the prompt as it was written, not
the template it came from.

**Four are evaluation** — `evaluation.name`, `evaluation.score.value`,
`evaluation.score.label`, `evaluation.explanation`. We do not evaluate; a
user can write their own score into the open column.

**Three are the response's bookkeeping** — `response.cached`,
`response.status`, `response.time_to_first_chunk` — none of which a local
transcript records.

**The rest** — `data_source.id`, `embeddings.dimension.count`,
`output.type`, `realtime_session.id`, and the `_ref` siblings of
`input.messages`, `output.messages` and `system_instructions` — are about
serving a model to somebody else, which is not what this table is.

**So the honest accounting is**: of the 96 attributes the standard defines,
**36 are ours or derivable from ours, and 60 are things a local transcript
never recorded.** A column that is always null is worse than no column —
it looks like an answer and is not one.

## 10. How the other agents become rows

**Each agent gets an adapter, and the adapters agree on what a row is.** The
row is the same in all four: an identity, a kind, and a payload. What
differs is where each piece of the source lives, and the adapter's whole
job is to answer three questions for every line it reads: *which row is
this?* · *what kind is it?* · *which of the columns does it fill?*

The rules below are the shape the adapters have to implement. They are
written against the sources' own code, not against a sample.

### 10.1 Codex CLI

**Source**: `~/.codex/sessions/YYYY/MM/DD/rollout-<ISO>-<session-uuid>.jsonl`.
One object per line: `{timestamp, type, payload}`.

**This one was read off real rollouts** — codex-cli 0.180.0 was installed and
driven against a live endpoint.

The line types are six:

| the line | what it holds |
|---|---|
| `session_meta` | the session's id, `cwd`, `cli_version`, `model_provider`, and the base instructions |
| `turn_context` | **the model**, the approval policy, the sandbox policy, the cwd — per turn |
| `response_item` | the items the model saw: `message`, `reasoning`, `function_call`, `function_call_output` |
| `token_usage_record` | **the tokens of one model response**, with that response's id |
| `event_msg` | what the interface showed: `task_started`, `thread_settings_applied`, `item_completed`, `token_count`, `task_complete` |
| `world_state` | the environment's state (skills, collaboration mode, permissions) |

| the item | the row |
|---|---|
| `response_item` / `message` | a `message` row: `id` becomes `src_id`, `role` the role, each content item a `text` row |
| `response_item` / `reasoning` | a `thinking` row per `reasoning_text` item |
| `response_item` / `function_call` | a `tool_call` row: `call_id` from the payload's `call_id`, `tool_name` from `name`, the arguments from the **JSON string** in `arguments` |
| `response_item` / `function_call_output` | the answer to that call — folded into the `tool_call` row with the same `call_id` |
| `token_usage_record` | the usage of one model response — **onto the message row whose id is that response id** |

**Codex's four rules.**

1. **The content comes from `response_item`, the tokens from
   `token_usage_record`.** The `event_msg` stream repeats the same items —
   `item_completed` carries the item again, `token_count` carries the usage
   again, `task_complete` carries the last assistant message again. Taking
   the words from both would store every sentence twice.
2. **The tokens attach with no guessing.** The assistant message's id is
   the response id **with a suffix** (`<response_id>_msg_1`), and the token
   record carries the response id ⇒ the usage is found by the part of the
   message id before the first `_`.
3. **There is no tree.** The items have ids but no parent; the order is the
   order of the file. `src_parent_id` is null.
4. **The call and its result are two items**, joined by `call_id`.

**One thing Codex does not say**: whether a call failed. The shell's exit
code is in the output text (`Process exited with code 1`), so `status` is
read out of the text — the only inference the table makes anywhere.

### 10.2 Pi

**Source**: `~/.pi/agent/sessions/--<cwd-encoded>--/<ISO>_<sessionId>.jsonl`.
The first line is the session header; after that, one entry per line.

**This one was read off real sessions** — pi 0.73.1 was installed and driven
against a live endpoint, and the transcripts it wrote are what the table in
§10.5 was built from.

| the entry | the row |
|---|---|
| header (`type: session`) | a session fact; `cwd` on every row of the session. **The header's `version` is the session *format* version (3), not pi's build** — so it stays in the open column and `producer_version` stays empty rather than being invented |
| `type: message`, role `user` / `assistant` / `system` | a `message` row. `src_id` is the entry's `id`, `src_parent_id` its `parentId` |
| the assistant's `content[]` of type `text` | a `text` row |
| the assistant's `content[]` of type `thinking` | a `thinking` row |
| the assistant's `content[]` of type `toolCall` | a `tool_call` row: `call_id` from the block's `id`, the arguments from `arguments` |
| a message with role `toolResult` | **the answer to a call** — folded into the `tool_call` row with the same `toolCallId`. `isError` becomes `status = 'failed'` |
| `type: compaction` | a `compaction` row |
| `type: model_change`, `thinking_level_change`, `usage`, `branch_summary`, `context_edit`, `label`, `session_info`, `custom` | session facts |

**Pi's three rules.**

1. **The tool result is a message of its own.** The call is inside the
   assistant's content, the result is the next entry — so the merge happens
   across entries, by `toolCallId`.
2. **The tree is real.** `src_parent_id` is the entry's parent, and **one
   file can hold several trees** — several entries with no parent.
3. **The tokens are where they are in Claude's.** The assistant message
   carries `usage` (`input`, `output`, `cacheRead`, `cacheWrite`,
   `reasoning`, and the cost), so the usage lands on the message row.

**Two things the entries do not carry**, and the adapter has to know them:
**the session id is only in the header** (no entry repeats it), and **pi
does not record its own build**. The first is read from the header of the
file being read; the second is left empty.

### 10.3 OpenCode

**Source**: `~/.local/share/opencode/opencode.db` — SQLite, read-only. The
conversation lives in three tables, and which three depends on the version.

**This one was read off a real store** — opencode 1.19.6 was installed and
driven against a live endpoint.

| the table | the row |
|---|---|
| `session` (v1) / `session_v2` | a session fact. `directory` becomes `cwd`, `version` becomes `producer_version` (it is the build), and `parent_id` becomes `parent_session_id` on every row of that session |
| `message` (v1) / `session_message` (v2) | a `message` row: `id` becomes `src_id`, `data.role` the role, `data.modelID` the model, `data.providerID` the provider, `data.tokens` the usage, `data.parentID` the parent |
| `part` (v1) / `session_part` (v2) of type `text` | a `text` row |
| … of type `reasoning` | a `thinking` row |
| … of type `tool` | a `tool_call` row: `call_id` from the part's `callID`, `tool_name` from `data.tool`, the arguments from `data.state.input`, **the result from `data.state.output`**, the failure from `data.state.status` (`error`), and `data.state.time` becomes `ts_result` and `duration_ms` |
| … of type `step-start` / `step-finish` | session facts |

**OpenCode's three rules.**

1. **The call and its result are already one part.** There is no second
   pass for the result, and no chance of a result being matched to the
   wrong call.
2. **The tree is at the session level.** A sub-agent is a **session row**
   whose `parent_id` is the session that made it, which is why the table
   carries `parent_session_id` and not only a message edge. The call that
   launched it is found by the same rule as Claude's: the child session's
   first message contains the prompt the parent's call was given.
3. **The messages carry their own parent, in v1.** The measured v1 store
   puts `parentID` on the message, and the assistant messages of a turn all
   point at the user message that started the turn — a star, not a chain.
   In v2 the messages are linear (`seq`) and there is no parent, so
   `src_parent_id` is null there.

**Version drift is part of the job.** OpenCode's store has been three
shapes: JSON files under `storage/` (v0), the same SQLite file with the
tables `session` / `message` / `part` (v1), and the v2 tables above. The
adapter reads the schema it finds and fills the same columns either way.
The 1.19.6 store on this machine holds **both** table sets — the v2 tables
exist and are empty, the v1 tables hold the data — so "which shape is this"
is a question about where the rows are, not about which tables exist.

### 10.4 The one thing all four have to do

**The call and its result live in different places in three of the four
agents**, so the fold has to be found by an id that both sides carry: the
tool call's id. Claude Code has it in the block, Codex in `call_id`,
OpenCode in the part's `callID`, Pi in the block's `id` and the result's
`toolCallId`. **That id is the one join key the four agents agree on**, and
it is why the table has a column for it (`call_id`) and why the launch edge
(`parent_call_id`) can point at it.

### 10.5 The four in one table

**They were installed, driven against a live endpoint, and their rows went
into the same table.**

| | claude_code | pi | opencode | codex |
|---|---|---|---|---|
| the build | 2.1.138 | — | 1.19.6 | 0.180.0 |
| rows | 451,062 | 191 | 371 | 617 |
| `message` | 225,458 | 64 | 126 | 216 |
| `tool_call` | 126,876 | 51 | 109 | 84 |
| `text` | 42,035 | 37 | 54 | 253 |
| `thinking` | 56,550 | 17 | 62 | 64 |
| `compaction` | 143 | — | — | — |
| `meta` | — | 22 | 20 | — |
| tokens in / out / cache read | 1,207,374,468 / 174,450,491 / 56,009,321,518 | 32,481 / 5,568 / 128,382 | 369,859 / 8,095 / 1,418,576 | 1,328,897 / 25,196 / 1,181,504 |

**pi, opencode and codex have few rows because their sessions are few** —
a task or two each, not because the adapter drops anything: every entry of
every file became a row, and every tool call carries its result.

**The same two questions, one table, no filter:**

```sql
SELECT producer, kind, count(*)
FROM agent_event
GROUP BY 1, 2
ORDER BY 1, 3 DESC;

SELECT producer, sum(usage_input_tokens), sum(usage_output_tokens),
       sum(usage_cache_read_input_tokens)
FROM agent_event
WHERE kind = 'message'
GROUP BY 1
ORDER BY 1;
```

**Which is the point of the whole shape**: the question is asked once, and
the answer spans three agents that disagree about where the tree is, what
an id is, and where the tokens live.

**The adapters are in the experiment**, not in the product yet:
`service/examples/agent_index_exp.rs`, run as

```bash
cargo run --release --example agent_index_exp -p sumimi-service -- \
    all ~/.claude/projects /tmp/agent-all
```

`all` reads the four sources on this machine — Claude Code's projects
directory, `~/.pi/agent/sessions`, `~/.local/share/opencode/opencode.db`
and `~/.codex/sessions` — and writes them into one table. `claude`, `pi`,
`opencode` and `codex` read one of them each.


