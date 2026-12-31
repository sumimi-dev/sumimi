# The agent index — the scenarios, the actions, and the SQL

> **This branch** — what it is, what is on it, how to run it: [`BRANCH.md`](../BRANCH.md).


**This document is for the agent that will use the index.** Not for a
reader who wants to understand how it was built — that is
[`AGENT-INDEX.md`](../AGENT-INDEX.md) (the table) and
[`AGENT-CONSOLE.md`](../AGENT-CONSOLE.md) (the product around it). This
one answers a narrower question: *an agent wants to know something about
what the agents on this machine did; what does it run, and what does it
get back?*

**So it is a catalogue of actions.** Each action is something an agent
does: orient itself, drill into a session, measure what a session cost,
relate a sub-agent to the call that launched it, compare two cohorts,
audit a day, dig out the line the table threw away. Each action carries
the SQL that does it, the shape of the answer, and — the part that makes
this document a requirements document as well — **its state**:

| state | what it means |
|---|---|
| **works** | it runs today, against the real corpus, and the answer is complete |
| **partial** | it runs, but the answer is bounded by a gap named in the same block |
| **needs** | the design exists, the piece is not built; §7 says which one |

**Every SQL here was run against the real corpus** — 452,241 events, 202
sessions, 43 conversations, 544 sub-agents, four producers, 2026-05-05 to
2026-12-30 — with the product's own DuckDB (`dudb`). The timings quoted
are from those runs. A query in this document that has not been run does
not appear here.

**Companion documents.** `AGENT-INDEX.md` is the design of the table (the
DDL, where every column comes from, the OpenTelemetry correspondence).
`AGENT-CONSOLE.md` is the product around it (audit, cost, evaluation,
history, compression). This document is the seam between them: the table
becomes a set of things an agent can do.

---

## 0. How to read this

**Parameters** are written `$NAME` and are substituted by the caller.
Every query is **one statement** — `dudb` runs one statement per
invocation, and `ATTACH` does not survive the call, so a multi-statement
script is a script, not a query.

**And `$NAME` is this document's notation, not DuckDB's.** DuckDB reads
`$name` as a *prepared-statement parameter*, so a query pasted with the
placeholders still in it comes back with "Wrong number of parameters
passed to query". **Substitute before you run** — the tests do exactly
that, and the substitution table is in
`service/tests/agent_index_doc.rs`.

**A query that opens with a comment needs `--` before it**, or the
driver reads the comment as a flag:

```bash
dudb --db /tmp/agent-everything/agent.duckdb sql -- "
SELECT count(*) FROM agent_event WHERE kind = 'message';"
```

**Every query that returns rows carries a `LIMIT`.** A session can be
hundreds of thousands of rows; a query without a limit is a query that
fills the caller's memory.

**Every query here has a test.** The queries live in
`service/tests/agent_index/`, each one with its answer written down
against a small fixture that has the shapes of the real corpus (§9).
`scripts/agent-index-tests.sh` runs them; a Rust test checks that the
document and the test file still say the same thing, so a query cannot
change here without changing there.

**The dialect is DuckDB.** `read_parquet`, `json_each`,
`quantile_cont`, `date_trunc`, `list`, `unnest` all work.

**The layers.** There are three, and a query has to say which it means:

| layer | what it is | how it is read | state |
|---|---|---|---|
| hot | the `agent_event` table in a DuckDB file | `SELECT ... FROM agent_event` | works |
| cold | sealed Parquet shards of the same schema | `read_parquet('<cold>/**/*.parquet')` | designed |
| archive | the original transcripts, verbatim, zstd | decompress and grep (12–70 s) | needs (#488) |

A query that asks for a *number* asks it of the union (§2.I4), because
the union is a scan of both tiers and the number is what the number is
for.

---

## 1. The contract

**What an agent may rely on, without reading the collector's source.**

### 1.1 Six kinds of row, and the two that say which

One table. The transcripts are JSONL — a line per message, a message
carrying a list of blocks — and the index takes both apart.

| `kind` | `type` | one row is | it carries |
|---|---|---|---|
| `message` | `prompt` / `message` | one message | its id, role, model, moment, **its tokens** |
| `text` | `text` | one block of prose | the words |
| `thinking` | `thinking` | one block of thinking | the model's thinking |
| `tool_call` | `tool` | one tool call | **the call and its result together** |
| `compaction` | `compaction` | one compaction boundary | the payload in the open column |
| `meta` | `meta` | one metadata line | the title, the permission mode, the last prompt |

**`type` is the kind, refined into one vocabulary the four producers
share.** `kind` says what the source called it; `type` says what it is.
`status` says how it ended — `ok`, `failed`, `blocked_by_user`,
`interrupted` — and **a call the user refused is not a call that
failed** (that distinction used to be a boolean, and it was wrong:
17 refusals were counted as failures).

**`turn_id` says which turn the row belongs to** — the last user input
before it. The producers count their turns the same way (Claude Code's
`interaction`, Codex's turn), and we measured their boundaries against
the transcripts: they agree.

**`prompt_id` is the prompt's own id** — the transcript's `promptId`,
which is the same id the producers publish (`prompt.id`), so a row of
ours can be joined with a row of theirs.

### 1.1a The three tables

| 表 | 一行是 | 装什么 |
|---|---|---|
| `agent_event` | 一步发生的事 | 消息 · 散文 · 思考 · 一次调用 · 压缩边界 |
| `agent_session_fact` | 一条关于**会话**的事实 | 标题 · 权限模式 · 最后一次输入 · 附上的技能 · 队列 |
| `agent_file_version` | 一个文件的一个版本 | 路径 · 版本 · 备份的名字 · 时刻 |

⇒ ⇒ **一件关于会话的事不是一步发生的事。** 标题、权限模式、附上的技能 —— 这些说的是"这场会话是什么样"，不是"它做了什么" ⇒ ⇒ 它们有自己的表，于是"会话叫什么名字"是一列的谓词，不必去开放列里翻 JSON。

⇒ ⇒ **文件版本也是。** 转录里存的是指针（备份的名字、时刻、版本号），内容在 agent 自己的备份仓里 ⇒ ⇒ 一行一个版本，查询就是一次扫描 —— 以前是把那个 JSON 展开成 851,883 行，要 5–7 秒。

### 1.1b The payload — one column

**Everything a row has to say, in one column, `body`.** Four segments,
always four, separated by a control character:

```
what was said │ what was thought │ what was asked │ what came back
```

⇒ ⇒ **Why one column and not four.** The compressor works per column, so
a column that holds a request and its answer lets the second half be
matched against the first. Measured on the real corpus: the tool rows'
input and output in one column are **10.3% smaller** than in two. (And
measured the other way: a column whose *shape* varies with the row's
kind — two segments here, one there — compresses **worse** than four
fixed columns, which is why the count never changes.)

⇒ ⇒ **The cost**: a question about the words is now a `LIKE` over a
column that holds more than the words. The columns that answer
questions without reading the payload are still columns — `tool_name`,
`in_file`, `in_cmd`, `status`, `usage_*`, `ts`.

⇒ ⇒ **How many columns the payload should have — measured, three ways**
(same 450,644 rows, zstd 22):

| 形状 | Parquet |
|---|---|
| **one column** (today) | **96.0 MB** |
| three columns (prose · thinking · the call's payload) | 96.3 MB |
| four columns (prose · thinking · the request · the answer) | ~107 MB |

⇒ ⇒ **The rule that falls out**: **the request and its answer must be
in the same column** (splitting them costs 10.3% — the answer repeats
fragments of the request), while **splitting the unlike parts buys
almost nothing** (0.3%). ⇒ ⇒ And **more columns are better for the
predicates** — that is where a question becomes a column instead of a
string match.

### 1.2 The seven invariants

1. **The tokens live on the message row only.** A message with three
   blocks has one row carrying its usage. So `sum(usage_output_tokens)`
   over `kind='message'` counts each turn exactly once.
2. **The result belongs to the call.** A tool's output is not the user's
   words; it is the tool's answer. It is folded into the call row, so
   `status`, `duration_ms` and `body` are column predicates on one row
   per call.
3. **A message is one row.** Claude Code copies the parent's lines into
   every sub-agent's file — one message arrived eight times on this
   machine, and its tokens were counted eight times. The copies are
   dropped at ingest (measured: −39% on the cost, −1.7% on the bytes).
4. **The paths stay as they were recorded.** Absolute from the tool
   inputs, project-relative from the file snapshots. They are not
   rewritten into one namespace; an analysis runs against the paths that
   were true then.
5. **There is no line number and no source path on the row.** The row is
   the record; it does not point back at the transcript. (Two columns
   would make it point — §7.)
6. **Every row says which agent wrote it.** `producer` names the agent
   (`claude_code`, `codex`, `opencode`, `pi`), `producer_version` the
   build, `provider` the model provider *if the source said so*.
7. **A row's identity is `(producer, src_id, kind, ord)` — and only
   when `src_id` is not empty.** The four agents do not agree on what an
   id is, so there is one `src_id` holding whatever the source called
   it. §1.6 has the measured counts, because the naive version of this
   claim (`(producer, src_id)`) is wrong: it is not unique, and 79,235
   rows have no source id at all.
8. **How a block finds its message is producer-specific.** Measured on
   this corpus:

   | producer | the block's `src_id` **is** a message's `src_id` | the block's `src_parent_id` is a message's `src_id` |
   |---|---|---|
   | `claude_code` | **54,967 / 54,967 thinking · 41,530 / 41,530 text** | 46,171 · 36,687 |
   | `pi` | **37 / 37 text · 17 / 17 thinking** | 10 · 0 |
   | `opencode` | 0 | **58 / 58 thinking · 39 / 39 text** |
   | `codex` | 89 / 93 text | 0 |

   So **Claude Code and Pi put the block under the message's id**
   (`src_id`), **OpenCode puts the block's own id in `src_id` and the
   message's id in `src_parent_id`**, and **Codex has no tree at all** —
   its thinking rows carry no id to join on. The same holds for the tool
   calls: 124,091 of 124,091 Claude Code calls carry the message's
   `src_id`, all 100 OpenCode calls carry it in `src_parent_id`, and
   none of Codex's 68 do.

   **This is why one query cannot find "the message that made this call"
   for all four.** §B2 gives the form per producer.

### 1.3 What the corpus looks like today

| | |
|---|---|
| rows | **452,241** events (`message` 225,864 · `tool_call` 127,120 · `thinking` 56,693 · `text` 42,379 · `compaction` 143) |
| beside it | **94,566** session facts (`agent_session_fact`) · **869,267** file versions (`agent_file_version`, 3,331 distinct paths) |
| producers | `claude_code` 451,062 · `codex` 617 · `opencode` 371 · `pi` 191 |
| sessions | 202 · conversations (`slug`) 43 · sub-agents (`agent_id`) 544 |
| span | 2026-05-05 → 2026-12-30 |
| size | **96.5 MB** of Parquet for the events, **5.9 MB** for the session facts, **0.7 MB** for the file versions — **103.0 MB** in all (20.8x of the raw) |

### 1.4 The names — `src_id`, `message_id`, `response_id`

**The question this section answers: is `src_id` the standard's, and
should it be called `message_id`?** No to both, and the reason is worth
stating because the name looks wrong for two of the four agents.

**What the standard defines.** The registry's 96 attributes hold **nine**
whose name ends in `.id` — and only **four** of them name something this
table holds:

| our column | the standard's attribute |
|---|---|
| `session_id` | `gen_ai.conversation.id` |
| `agent_id` | `gen_ai.agent.id` |
| `call_id` | `gen_ai.tool.call.id` |
| `response_id` | `gen_ai.response.id` |

The other five are for things a local transcript never records:
`main_agent.id` (derived when exporting), `request.previous_response.id`,
`memory.store.id`, `data_source.id` and `realtime_session.id`.

**And there is no message id among the nine.** A message in `gen-ai` is
a role and a list of parts (`gen_ai.output.messages`), and the parts are
not ided. So `src_id` is **ours**, and it is ours because the four
agents disagree on what an id is:

| producer | what `src_id` holds on a message row | what it holds on a call row |
|---|---|---|
| `claude_code` | the transcript's `uuid` | **the same uuid** — the message that made the call |
| `pi` | the entry's 8-hex id | **the same 8-hex id** |
| `opencode` | the message's `msg_…` | the **part's own** `prt_…` (the message's id is in `src_parent_id`) |
| `codex` | the item's `msg_01a2…`, empty on some rows | empty (the id is in `call_id`) |

**Why not `message_id`.** Two reasons, and the second is the decisive
one:

1. **It would be a lie for two of the four.** In OpenCode a call row's
   id is the *part's*, and in Codex a call row has no id of its own at
   all. A column called `message_id` would promise something the data
   does not always have.
2. **The API's message id already has a home.** The API that served
   the model returns an id for the response — in Claude Code's
   transcript that is `message.id`
   (`077a1cb15af4700b476ba12b1ccd932c` on this machine, which is the
   gateway's format, not Anthropic's), and it lands in `response_id` —
   which the standard names `gen_ai.response.id`. A second column called
   `message_id` would sit next to it and mean a different thing. (The
   bench's OpenCode source schema does have a `message_id` column; it is
   that source's name for its own ids, and it became `src_id` like the
   rest.)

**So `src_id` stays**, it means *the source's own id for the row's
unit*, and `src_parent_id` means *the source's own parent pointer*.
Both are listed in `AGENT-INDEX.md` §9 as "nothing in the standard" —
which is exactly right, and the only two identity columns that are.

**The difference that matters at the keyboard.** `src_id` finds the row
back, in any of the four agents, because it is the id that agent used.
`response_id` finds **the response** — the one turn the API served.
They are not interchangeable, and a query that joins on the wrong one
finds nothing.

**And the parameters in this document are named after the columns.**
`$SESSION_ID`, `$SRC_ID`, `$CALL_ID`, `$AGENT_ID`, `$SLUG` — a
parameter that binds to a column is called that column, so a query can
be read without a dictionary.

### 1.5 The times — what `ts` and `duration_ms` measure

**This is the second thing an agent gets wrong, and it is worse than the
id.** Two columns carry a time, and they do not mean the same thing in
every producer.

**`ts` is on the message row, and mostly nowhere else.** Measured on
this corpus:

| producer | `message` rows with a `ts` | `tool_call` | `text` | `thinking` |
|---|---|---|---|---|
| `claude_code` | 344,664 / 344,664 | **124,091 / 124,091** | **41,530 / 41,530** | **54,967 / 54,967** |
| `pi` | 64 / 64 | 51 / 51 | 37 / 37 | 17 / 17 |
| `opencode` | 106 / 106 | 100 / 100 | 39 / 39 | 58 / 58 |
| `codex` | 100 / 100 | 68 / 68 | 93 / 93 | 51 / 51 |

**Claude Code's transcript does not timestamp a tool call.** It
timestamps the assistant's message and the tool's *result*, so the call
row has no time of its own — and neither do the text and thinking rows
(they are blocks of that same message).

**So the collector gives the block the message's time.** A block is
part of that line of the transcript, so it was written at that moment;
writing it down costs nothing and buys every question about *when*.
(Before that fix, all 124,091 Claude Code calls and 96,497 blocks had
a null `ts` — and a null `ts` means "no order", which quietly breaks
every timeline.)

**The time is also recoverable from the row that has it.** A Claude Code
call row carries the message's `src_id`, so:

```sql
-- the call's moment, for every producer that has one
SELECT c.tool_name,
       COALESCE(c.ts, m.ts) AS called_at,
       c.ts_result          AS answered_at,
       c.duration_ms
FROM agent_event c
LEFT JOIN agent_event m
       ON m.producer = c.producer AND m.session_id = c.session_id
      AND m.src_id = c.src_id AND m.kind = 'message'
WHERE c.kind = 'tool_call'
ORDER BY called_at, c.call_id
LIMIT 50;
```

*works.* `COALESCE(c.ts, m.ts)` covers both: Claude Code takes the
message's time, the other three keep their own (their join finds
nothing, and `c.ts` is already there).

**And the same arithmetic works the other way round**, exactly:

```
ts_result - duration_ms  ==  the message's ts
```

for all 123,683 Claude Code calls that have both fields — average
difference 0.0 s, minimum 0.0 s. So the two columns are redundant, and
either one reconstructs the other. (The other 408 calls have no
`ts_result` — they are the ones still waiting.)

**`duration_ms` is not the tool's execution time.** It is whatever the
producer's source makes it:

| producer | how it is computed | what it therefore measures |
|---|---|---|
| `claude_code` | `ts_result - ts` (the assistant's message → the tool's answer) | **the whole round trip**: the model's own output time, the tool, and any pause |
| `pi` | `ts_result - ts` | the round trip |
| `opencode` | `end - start` of the tool part | **the tool's own duration** |
| `codex` | never set | nothing — all 68 are NULL |

**So the numbers are not comparable across producers**, and the tail is
the round trip's tail, not a slow tool:

| producer | calls | p50 | p95 | max |
|---|---|---|---|---|
| `claude_code` | 124,091 | 99 ms | **60 s** | **17 h 47 m** |
| `opencode` | 100 | 16.5 ms | 331 ms | 7.8 s |
| `pi` | 51 | 11 ms | 155 ms | 10.4 s |
| `codex` | 68 | null | null | null |

**The 17-hour "call" is not a slow tool** — it is a session that sat
idle overnight, and the gap between the assistant's message and the
answer includes all of it. **Never rank calls across producers by
`duration_ms`**, and read Claude Code's number as "how long until the
answer came back", not "how long the tool took".

### 1.6 What a row is, per producer

**The table is producer-neutral in its vocabulary, not in its
semantics.** The same column names, the same six kinds, one table — and
**a row means a different thing in each of the four agents.** This is
the table's central property, and it is the thing to hold on to when
reading any query below.

#### The grain — what one row is

| producer | one row is | the call row's `src_id` is |
|---|---|---|
| `claude_code` | **one block of a message** (or the message itself) | **the message's id** — several rows share it |
| `pi` | **one entry** (a message, a tool call, a tool result) | that entry's id |
| `opencode` | **one part of a message** | **the part's own id** (`prt_…`); the message's id is in `src_parent_id` |
| `codex` | **one item of a rollout** | **empty** — the id is in `call_id` |

So the same `kind = 'tool_call'` is four different things: a block of a
message, an entry, a part, and an item. **The kind vocabulary is
shared; the grain is not.**

#### The identity — which key names one row

| key | distinct | rows | collisions |
|---|---|---|---|
| `(producer, src_id)` | 246,300 | 552,023 | **305,723** |
| `(producer, src_id, kind, ord)` | 471,016 | 471,016 (the rows with an id) | **0** |

**Both are wrong on their own.** The first is not unique — in Claude
Code and Pi the message row and its blocks share one `src_id`. The
second is unique **except for the rows with an empty `src_id`**, and
those are:

| producer | rows with no source id | what they are |
|---|---|---|
| `claude_code` | 80,679 (14.7%) | the metadata lines (`ai-title`, `file-history-snapshot`, …) |
| `codex` | 297 (36.1%) | 84 tool calls (the id is in `call_id`) · 205 metadata · 4 messages · 4 texts |
| `pi` | 11 (5.4%) | the metadata lines |
| `opencode` | 20 (3.4%) | the metadata lines |

**So: a row is named by `(producer, src_id, kind, ord)`, and 81,007
rows (14.7%) have no source id to name it with.** Those rows are the
metadata — the title, the permission mode, the last prompt, the file
snapshot — and they are reachable by `(producer, session_id, msg_type)`
instead.

Excluding the rows with no id, one id names:

| producer | rows | ids | rows per id |
|---|---|---|---|
| `opencode` | 495 | 495 | **1.00** — every part has its own id |
| `claude_code` | 585,872 | 365,284 | 1.60 — the message and its blocks |
| `codex` | 236 | 147 | 1.61 |
| `pi` | 191 | 86 | 2.22 |

#### The columns — what each producer fills in

**Most columns are uniform in name and not in content.** The ones that
bite:

| column | `claude_code` | `pi` | `opencode` | `codex` |
|---|---|---|---|---|
| `duration_ms` | the **round trip** | the round trip | **the tool's own** | **NULL** |
| `model` on a call row | **NULL** | the model | the model | the model |
| `provider` | **NULL** (the source does not say) | the provider | the provider | the provider |
| `slug` | the conversation's name | NULL | the session's name | NULL |
| `agent_id`, `parent_call_id` | the sub-agent and its launch | NULL | NULL | NULL |
| `parent_session_id` | NULL | NULL | **NULL — designed, not written** | NULL |
| `cwd` | the working copy | the working copy | the working copy | the working copy |
| `ts` | the moment | the moment | the moment | the moment |

#### The rule that follows

**Either filter by producer, or use the columns whose meaning is
uniform.** A query that compares the four agents without saying
`WHERE producer = ...` is comparing four different things — and the
columns most likely to be compared (cost, duration, failures) are
exactly the ones that differ.

The uniform ones, the safe ones: `ts` · `cwd` · `git_branch` · `kind` ·
`type` · `status` · `role` · `tool_name` · `body` · `in_file` ·
`in_cmd` · `usage_*` (on the message rows) · `src_id` (as the source's
own name) · `session_id` · `slug` (where it exists) · `turn_id` (where
the producer says where a turn starts).

---

## 2. The actions



### A — Orient: what is in here?

#### A1. What is in the index?

```sql
SELECT producer, kind, count(*) AS rows,
       count(DISTINCT session_id) AS sessions
FROM agent_event
GROUP BY 1, 2
ORDER BY 1, 3 DESC, 2
LIMIT 50;
```

*works.* 14.5 ms. The shape of the whole thing in one screen.

#### A2. What happened lately?

```sql
SELECT slug, session_id,
       min(ts) AS started, max(ts) AS ended,
       count(*) FILTER (WHERE kind = 'message')     AS messages,
       count(*) FILTER (WHERE kind = 'tool_call')  AS calls,
       count(DISTINCT agent_id) FILTER (WHERE agent_id <> '') AS sub_agents
FROM agent_event
GROUP BY slug, session_id
ORDER BY started DESC, session_id
LIMIT 20;
```

*works.* 11.7 ms over the whole table.

#### A3. Which producers, and how are they different?

```sql
SELECT producer,
       count(*) AS rows,
       count(DISTINCT session_id) AS sessions,
       count(*) FILTER (WHERE kind='message')     AS messages,
       count(*) FILTER (WHERE kind='tool_call')  AS calls,
       count(*) FILTER (WHERE agent_id <> '')    AS subagent_rows,
       count(*) FILTER (WHERE parent_call_id <> '') AS launch_edges,
       count(*) FILTER (WHERE parent_session_id <> '') AS session_edges
FROM agent_event
GROUP BY 1
ORDER BY 2 DESC, 1;
```

*works.* The last two columns are the three tree edges (§4 of
`AGENT-INDEX.md`): the message edge, the launch edge, the session edge.
Today `parent_call_id` carries 190,495 rows (Claude Code's launch edge)
and `parent_session_id` carries **zero** — OpenCode's session edge is
designed but not written yet (§7).

#### A4. Which model was serving, and does the source say who?

```sql
SELECT producer, model, provider,
       count(*) AS turns,
       sum(usage_input_tokens)  AS input,
       sum(usage_output_tokens) AS output
FROM agent_event
WHERE kind = 'message'
GROUP BY 1, 2, 3
ORDER BY turns DESC, 1, 2
LIMIT 50;
```

*partial.* `provider` is empty for every `claude_code` row: the source
does not name a provider, so the column does not guess one. The model
name carries it (`claude-…`, `gpt-…`, `MiniMax-…`), and the price table
(§7) is where that mapping lives. **Do not derive the provider in SQL** —
that is how a wrong price gets charged.

### B — Drill: what exactly happened?

#### B1. Read one session, in order

```sql
SELECT tool_name, kind, agent_id, ord, ts,
       substr(body, 1, 400) AS body,
       usage_output_tokens
FROM agent_event
WHERE session_id = $SESSION_ID
ORDER BY ts, ord, kind, src_id
LIMIT 500;
```

*works.* Sub-agents included: they carry the same `session_id`.
For the conversation alone, add `AND agent_id = ''`.

#### B2. Read one turn — the message and its blocks

```sql
-- claude_code and pi: the blocks carry the message's own src_id
SELECT kind, ord, tool_name, call_id,
       length(body) AS body_len,
       usage_input_tokens, usage_output_tokens,
       usage_cache_read_input_tokens, usage_cache_write_input_tokens
FROM agent_event
WHERE session_id = $SESSION_ID AND src_id = $SRC_ID
ORDER BY ord, kind
LIMIT 50;
```

*works, for Claude Code and Pi* — they put the block under the message's
id, so the blocks of a message are one predicate away, not a join. This
is the single most useful join in the table, and it covers 224,016 of
the 225,097 blocks in this corpus.

**The one form that covers all three producers that have a tree:**

```sql
-- opencode keeps the block's own id in src_id and the message's id in
-- src_parent_id, so both are tried
SELECT kind, ord, tool_name, call_id, src_id, src_parent_id,
       length(body) AS body_len
FROM agent_event
WHERE session_id = $SESSION_ID
  AND ($SRC_ID = src_id OR $SRC_ID = src_parent_id)
ORDER BY ord
LIMIT 50;
```

*works.* **Codex has no tree** — its thinking rows carry no id to join
on, so a Codex turn's blocks are found by time, not by id:

```sql
-- codex: no tree, so the blocks are the ones in the same instant
SELECT kind, ord, tool_name, call_id, ts
FROM agent_event
WHERE session_id = $SESSION_ID AND kind <> 'message'
  AND ts BETWEEN $TURN_TS AND $TURN_TS + INTERVAL 1 SECOND
ORDER BY ts
LIMIT 50;
```

*works.* (§1.2, invariant 8, has the measured counts behind all three
forms.)

#### B2b. The row's own text — the original, verbatim

```sql
SELECT type, tool_name,
       split_part(body, chr(31), 1) AS said,
       split_part(body, chr(31), 2) AS thought,
       split_part(body, chr(31), 3) AS asked,
       split_part(body, chr(31), 4) AS answered,
       length(body) AS body_bytes
FROM agent_event
WHERE session_id = $SESSION_ID AND src_id = $SRC_ID
ORDER BY ord, type
LIMIT 50;
```

*works.* **The original text is in the table, word for word** — what the
transcript said is what `body` holds, and the four segments are what was
said, what was thought, what was asked, and what came back. So "find
the original" is a query, not an archaeology: no path, no line number,
nothing to look up. (The table does not say *which file* the text came
from — the producer's own id is on the row, and that is enough to find
the row again.)

#### B3. Read one tool call, with its result

```sql
SELECT tool_name, ts, duration_ms, status,
       in_cmd, cmd_prog, in_file, in_desc,
       substr(body, 1, 2000) AS body,
       substr(result_stderr, 1, 500) AS stderr,
       result_patch
FROM agent_event
WHERE kind = 'tool_call' AND call_id = $CALL_ID
LIMIT 5;
```

*works.* The input is split into columns (`in_cmd`, `cmd_prog`,
`in_file`, `in_pattern`, `in_url`, `in_query`, `in_desc`) so the
*questions* are column predicates, not string matching. Whatever the
input was that has no column of its own is in the payload's third
segment — the request, in the same column as the answer.

#### B4. What was the model carrying, turn by turn?

```sql
SELECT ts, model,
       usage_input_tokens,
       usage_cache_read_input_tokens,
       usage_cache_write_input_tokens,
       cache_5m, cache_1h,
       usage_reasoning_output_tokens
FROM agent_event
WHERE kind = 'message' AND session_id = $SESSION_ID
ORDER BY ts
LIMIT 500;
```

*works.* The context the model carried at each turn. `usage_input_tokens`
is the uncached remainder; the cache columns are the rest.

#### B5. The open column — the residue each producer leaves

```sql
SELECT producer, msg_type, count(*) AS rows
FROM agent_event
WHERE kind IN ('compaction')
GROUP BY 1, 2
ORDER BY 3 DESC, 1, 2
LIMIT 50;
```

*works.* And to read one:

```sql
SELECT fact,
       json_extract_string(value, '$.error.error.message') AS error
FROM agent_session_fact
WHERE value LIKE '%"error"%'
LIMIT 20;
```

*works.* **The session's own facts have their own table** — the title,
the permission mode, the last prompt, the skills that were attached. The
open column is JSON. **Read it with the JSON functions, not with
`LIKE`.**

### C — Measure: what did it cost, and how long did it take?

#### C1. What did one session cost?

```sql
SELECT model,
       sum(usage_input_tokens)  AS input,
       sum(usage_output_tokens) AS output,
       sum(usage_cache_read_input_tokens)  AS cache_read,
       sum(usage_cache_write_input_tokens) AS cache_write,
       sum(cache_5m) AS cache_5m,
       sum(cache_1h) AS cache_1h,
       sum(usage_reasoning_output_tokens) AS thinking,
       count(*) AS turns
FROM agent_event
WHERE kind = 'message' AND session_id = $SESSION_ID
GROUP BY model
ORDER BY input DESC, model;
```

*works.* No join, no double counting — the tokens are on the message
rows, once each. **This is the shape of every cost query in the index.**

#### C2. What did the corpus cost, by day?

```sql
SELECT date_trunc('day', ts) AS day,
       producer, model,
       sum(usage_input_tokens)  AS input,
       sum(usage_output_tokens) AS output,
       sum(usage_cache_read_input_tokens) AS cache_read,
       sum(usage_cache_write_input_tokens) AS cache_write
FROM agent_event
WHERE kind = 'message'
GROUP BY 1, 2, 3
ORDER BY day DESC, producer, model
LIMIT 200;
```

*works.* The monthly bill, in SQL, without the bill.

#### C3. Is the cache earning its keep?

```sql
SELECT producer, model,
       sum(usage_input_tokens)  AS uncached_input,
       sum(usage_cache_read_input_tokens)  AS cache_read,
       sum(usage_cache_write_input_tokens) AS cache_write,
       round(100.0 * sum(usage_cache_read_input_tokens)
             / nullif(sum(usage_input_tokens)
                      + sum(usage_cache_read_input_tokens)
                      + sum(usage_cache_write_input_tokens), 0), 1) AS cache_hit_pct
FROM agent_event
WHERE kind = 'message'
GROUP BY 1, 2
ORDER BY cache_read DESC, 1, 2
LIMIT 50;
```

*works.* The ratio is the share of the model's context that came from the
cache. On this corpus the answer is "most of it" — which is the whole
reason Codex's wall clock and Pi's wall clock differ by 2.3x while their
output tokens differ by 1.3x.

#### C4. Which tools fail?

```sql
SELECT tool_name,
       count(*) AS calls,
       count(*) FILTER (WHERE status = 'failed') AS failed,
       count(*) FILTER (WHERE status = 'blocked_by_user') AS refused,
       round(100.0 * count(*) FILTER (WHERE status = 'failed') / count(*), 1) AS failed_pct
FROM agent_event
WHERE kind = 'tool_call'
GROUP BY 1
ORDER BY failed_pct DESC, tool_name
LIMIT 50;
```

*works.* `kind='tool_call'` is not optional: `status` is `ok` (not
NULL) on the text and thinking rows, so without it the denominator
becomes every row in the table (§4, trap 2).

#### C5. How long do the calls take?

```sql
SELECT tool_name,
       count(*) AS calls,
       quantile_cont(duration_ms, 0.5)  AS p50_ms,
       quantile_cont(duration_ms, 0.95) AS p95_ms,
       max(duration_ms) AS max_ms
FROM agent_event
WHERE kind = 'tool_call' AND duration_ms IS NOT NULL
GROUP BY 1
ORDER BY p95_ms DESC, tool_name
LIMIT 50;
```

*works.* The tail is long on purpose: a sub-agent started in the
background answers when it answers, and the median call is a tenth of a
second.

#### C6. What failed, and what did the failure say?

```sql
SELECT ts, tool_name, duration_ms, in_cmd, in_file,
       substr(body, 1, 500) AS body,
       substr(result_stderr, 1, 300) AS stderr
FROM agent_event
WHERE kind = 'tool_call' AND status = 'failed'
ORDER BY ts, call_id
LIMIT 100;
```

*works.* The failure taxonomy is the tool's own words, in the payload's
fourth segment or in `result_stderr`.

#### C7. Which turns ended badly?

```sql
SELECT producer, stop_reason, is_api_error, count(*) AS turns
FROM agent_event
WHERE kind = 'message'
GROUP BY 1, 2, 3
ORDER BY turns DESC, 1, 2
LIMIT 50;
```

*works.* `stop_reason` is the model's own reason for ending the turn
(`end_turn`, `max_tokens`, `tool_use`, `stop_sequence`); `is_api_error`
marks the turn that came back as an error. Both are sparse but real:
182,174 rows carry a `stop_reason`, 186 carry `is_api_error`.

### D — Relate: how do these rows hang together?

#### D1. The tree of a session

```sql
WITH turns AS (
  SELECT src_id, src_parent_id, role, model, ts, usage_output_tokens
  FROM agent_event
  WHERE kind = 'message' AND session_id = $SESSION_ID
)
SELECT t.ts, t.role, t.model, t.usage_output_tokens,
       (SELECT count(*) FROM agent_event b
        WHERE b.session_id = $SESSION_ID AND b.src_id = t.src_id AND b.kind <> 'message') AS blocks,
       (SELECT count(*) FROM turns p WHERE p.src_id = t.src_parent_id) AS parent_present
FROM turns t
ORDER BY t.ts, t.src_id
LIMIT 500;
```

*works.* The message tree is `src_parent_id`: a message's parent is the
message before it. The sub-agent tree is a separate edge (§D2), and both
live in the same `session_id`.

#### D2. What did a sub-agent do, and which call launched it?

```sql
SELECT a.tool_name AS launched_by_tool, a.ts AS launched_at,
       a.call_id AS launched_by_call, a.in_desc,
       b.kind, b.tool_name, b.ts,
       substr(b.body, 1, 200) AS body
FROM agent_event b
JOIN agent_event a ON b.parent_call_id = a.call_id
WHERE b.agent_id = $AGENT_ID
ORDER BY b.ts, b.src_id
LIMIT 200;
```

*works.* The launch edge is `parent_call_id`, and it attaches **544 of
544** sub-agents on this corpus, with zero orphan rows — measured, not
assumed. (The design recorded 517 of 517 when the corpus was smaller;
the attach is a whole-file property, so it holds as the corpus grows.)

For the sub-agent's own rows, without the join:

```sql
SELECT kind, tool_name, ts, substr(body, 1, 300) AS body
FROM agent_event
WHERE agent_id = $AGENT_ID
ORDER BY ts
LIMIT 500;
```

#### D3. Which conversations touched a file?

```sql
SELECT slug, session_id, ts, tool_name, in_file, in_cmd, in_desc
FROM agent_event
WHERE in_file = $FILE_PATH
ORDER BY ts DESC, call_id
LIMIT 200;
```

*works*, with the caveat of §4 trap 7: **the two path namespaces**.
Absolute paths come from the tool inputs; project-relative ones come from
the file snapshots. A lookup has to ask both:

```sql
SELECT slug, session_id, ts, tool_name, in_file
FROM agent_event
WHERE in_file = $FILE_PATH OR in_file = $REL_FILE_PATH
ORDER BY ts DESC
LIMIT 200;
```

#### D4. The file's own history

```sql
SELECT file_path, version, backup_file_name, ts
FROM agent_file_version
ORDER BY file_path, version
LIMIT 100;
```

*works, and it is a scan.* **The files the agent touched have their own
table** — one row per version, with the path, the version, the backup's
name and the moment. Before, this was the open column's JSON expanded
row by row: it cost **5–7 s** and expanded to **851,883 rows** for
3,276 files, because each snapshot line carried the whole map again.

### E — Compare: this against that

#### E1. Two cohorts

```sql
WITH cohort AS (
  SELECT CASE WHEN slug = $SLUG_A THEN 'A' ELSE 'B' END AS arm,
         session_id, kind, tool_name, status, duration_ms, ts,
         usage_input_tokens, usage_output_tokens
  FROM agent_event
  WHERE kind IN ('message', 'tool_call')
    AND slug IN ($SLUG_A, $SLUG_B)
)
SELECT arm,
       count(DISTINCT session_id) AS sessions,
       sum(usage_output_tokens) AS output_tokens,
       count(*) FILTER (WHERE kind='tool_call') AS calls,
       count(*) FILTER (WHERE status = 'failed') AS failures,
       quantile_cont(duration_ms, 0.5) AS p50_ms
FROM cohort
GROUP BY 1
ORDER BY 1;
```

*works.* The cohort arm is a `CASE` over a session attribute; the
measures are the same columns in every group, so the arms are comparable
by construction.

#### E2. Before and after a change

```sql
SELECT CASE WHEN ts < $CUTOFF THEN 'before' ELSE 'after' END AS arm,
       tool_name,
       count(*) AS calls,
       count(*) FILTER (WHERE status = 'failed') AS failed,
       round(100.0 * count(*) FILTER (WHERE status = 'failed')/count(*), 1) AS failed_pct
FROM agent_event
WHERE kind = 'tool_call' AND ts BETWEEN $FROM AND $TO
GROUP BY 1, 2
ORDER BY 2, 1
LIMIT 100;
```

*works.*

#### E3. The same work, three producers

The bench (§6) puts three agents on the same six tasks with the same
model. The comparison is not a cohort of rows in this table — it is three
runs of the same corpus, collected into three databases. The join is
done by the runner, not by SQL:

```sql
-- per run: the cost and the latency of one attempt
SELECT session_id,
       sum(usage_output_tokens) AS output_tokens,
       max(ts) - min(ts)       AS wall_clock
FROM agent_event
WHERE kind = 'message'
GROUP BY 1
ORDER BY 1
LIMIT 50;
```

*works* per run; the cross-run table is assembled by the runner.

### F — Judge: was it any good?

#### F1. The verdict of one run

```sql
SELECT session_id, model,
       sum(usage_output_tokens) AS output_tokens,
       max(ts) - min(ts)       AS wall_clock,
       count(*) FILTER (WHERE kind='tool_call') AS tool_calls
FROM agent_event
WHERE kind IN ('message', 'tool_call')
GROUP BY 1, 2
LIMIT 50;
```

*works*, but it is a **proxy**. A run's verdict is a checker, not a
token count. The bench keeps the verdicts beside the runs (§6), and
they belong in a table of their own — `agent_eval` (§7).

#### F2. Which model did the work?

```sql
SELECT model, producer,
       count(*) AS turns,
       sum(usage_output_tokens) AS output_tokens,
       sum(usage_cache_read_input_tokens) AS cache_read
FROM agent_event
WHERE kind = 'message'
GROUP BY 1, 2
ORDER BY output_tokens DESC
LIMIT 50;
```

*works.* The pairing of a model with a producer is the *only* way to
compare models fairly today: the same model behind two agents is the
one comparison the corpus already supports.

### G — Audit: who did what, and what did it cost?

#### G1. The trail

```sql
SELECT ts, producer, session_id, agent_id, kind, tool_name, in_cmd, in_file
FROM agent_event
WHERE ts BETWEEN $FROM AND $TO
  AND (kind = 'tool_call' OR kind = 'message')
ORDER BY ts, kind, call_id
LIMIT 1000;
```

*works.* This is the audit trail: who (producer, agent), when (ts), what
(the call and its input), in which conversation (session_id, slug), in
which working copy (`cwd`, `git_branch`).

#### G2. One person's day

```sql
SELECT date_trunc('day', ts) AS day,
       count(DISTINCT session_id) AS sessions,
       sum(usage_input_tokens) AS input,
       sum(usage_output_tokens) AS output,
       sum(usage_cache_read_input_tokens) AS cache_read
FROM agent_event
WHERE kind = 'message' AND cwd LIKE $CWD_PREFIX || '%'
GROUP BY 1
ORDER BY 1 DESC
LIMIT 60;
```

*works.* `cwd` is the working copy the agent was in — the closest thing
the index has to a person, because the index has no user column (and
does not need one: the transcripts do not carry a stable user id either).

#### G3. What left the machine?

```sql
SELECT ts, session_id, tool_name, in_url, in_query, in_desc,
       substr(body, 1, 300) AS body
FROM agent_event
WHERE kind = 'tool_call'
  AND (in_url <> '' OR in_query <> '' OR in_cmd LIKE '%curl%' OR in_cmd LIKE '%wget%')
ORDER BY ts DESC
LIMIT 200;
```

*partial.* The table records the URL the tool was given — but **the
table also holds the payloads that went out and came back**, in one
column, `body`. 415 rows carry `in_query` and 257 carry
`in_url`, so the *egress* question is answerable; the *secrets* question
is not, because the answer to "what was in the payload" is "everything
is still on disk, in the clear". That is a design gap, not a query gap
(§7, redaction).

### H — Retrieve: find the thing

#### H1. Substring search

```sql
SELECT kind, session_id, ts,
       substr(body, 1, 200) AS hit
FROM agent_event
WHERE body LIKE '%' || $Q || '%'
ORDER BY ts DESC, kind, src_id
LIMIT 50;
```

*works, and it is a full scan.* 5–9 ms on this corpus; on a corpus ten
times this size it is the slowest thing an agent will do. The three
columns it searches are exactly the three columns a full-text index would
cover, so the query does not change when that arrives — only its cost.

#### H2. The verbatim line

```sql
-- the row knows what it is; the archive knows what it said
SELECT producer, session_id, src_id, kind, ts
FROM agent_event
WHERE session_id = $SESSION_ID AND src_id = $SRC_ID
LIMIT 10;
```

*needs.* The row can be found; the original line cannot be read back
until the archive exists and the index carries `src_path` and `line_no`
to point into it (§7). This is the one gap that makes the index a
summary rather than a source.

### I — Operate: the index itself

#### I1. The compaction boundaries

```sql
SELECT session_id, ts, length(attrs) AS payload_bytes,
       substr(attrs, 1, 300) AS payload
FROM agent_event
WHERE kind = 'compaction'
ORDER BY ts DESC
LIMIT 50;
```

*works.* 138 rows today. A compaction is a point where the transcript
was summarized — the natural place to ask "what did the agent forget?".

#### I2. Reading a session as a transcript

```sql
SELECT ts,
       CASE kind
         WHEN 'message' THEN role
         ELSE kind
       END AS speaker,
       body,
       tool_name,
       duration_ms
FROM agent_event
WHERE session_id = $SESSION_ID
ORDER BY ts, ord, kind, src_id
LIMIT 2000;
```

*works.* The payload's segments are the transcript. The ordering is by
`ts` then `ord` — and `ts` is NULL on the compaction rows, so those sort
last (a deliberate side effect of the sort, but do not rely on it:
filter them out). **The session's own facts are not in this table at
all** — they are in `agent_session_fact`, and the files it touched are in
`agent_file_version`.

#### I3. The cold tier beside the hot one

```sql
SELECT * FROM agent_event
UNION ALL BY NAME
SELECT * FROM read_parquet('<cold>/**/*.parquet')
LIMIT 500;
```

*designed.* The union is by name, so a shard that gains a column does
not break the read.

#### I4. A number over both tiers

```sql
SELECT count(*) AS rows, min(ts) AS from, max(ts) AS to,
       sum(usage_output_tokens) AS output_tokens
FROM (
  SELECT * FROM agent_event
  UNION ALL BY NAME
  SELECT * FROM read_parquet('<cold>/**/*.parquet')
)
WHERE kind = 'message';
```

*designed.* **Ask the union for a number.** Pulling the rows out to
count them is the difference between a scan and a memory problem.

---

### J — Memory: find it

**One function turns the index into memory.** An agent that wants to
know *has this machine seen this before* asks it a question and gets
back rows it can cite.

#### J1. The function

```sql
SELECT producer, session_id, src_id, kind, ts, hits, score, snippet
FROM agent_search($Q);
```

*works.* The function lives in `scripts/agent-memory.sql` and is
installed into the index with one statement — a DuckDB macro, so it
**persists in the database file** and every later session sees it:

```bash
dudb --db /path/agent.duckdb sql -- "$(cat scripts/agent-memory.sql)"
```

**Its shape is the contract.** The parameters and the returned columns
do not change when the backend does. **Today the body scans** — `strpos`
over the payload, four segments and the command line. **Tomorrow it
reads a Tantivy index.** The call sites do not move; only the body of
the macro does.

| parameter | what it does | like ctx's |
|---|---|---|
| `q` | the words, space separated | the positional query |
| `n` | how many hits (20 by default) | `--limit` |
| `scope` | `all` · `transcript` · `calls` · `outputs` | `--content-scope` |
| `since` / `until` | the window | `--since` |
| `producer_filter` | one producer | `--provider` |
| `session_filter` | one session | `--session` |
| `file_filter` | one file | `--file` |
| `primary_only` | leave the sub-agents out | `--primary-only` |

**What it returns.** The row's identity (`producer` · `session_id` ·
`src_id` · `kind` · `ts`), `hits` (how many words hit), `score` (the
weighted score), `snippet` (the text around the first hit).

**How it ranks.** There is no BM25 yet: more words hit first, then the
newer row. `score` weights the segments the way ctx weights content —
what was said 1.0, what was thought 0.9, what was asked 0.8, what came
back 0.6. **When BM25 arrives `score` will mean the retrieval score**;
the columns, the order and the hits stay.

**It does not guess.** No hit is no hit. Nothing is filled in by
similarity — ctx's rule: *unknown does not mean unique*.

#### J2. The scopes

```sql
SELECT src_id, kind, hits, score
FROM agent_search($Q, scope := 'transcript');
```

```sql
SELECT src_id, kind, hits, score
FROM agent_search($Q3, scope := 'calls');
```

```sql
SELECT src_id, kind, hits, score
FROM agent_search($Q2, scope := 'outputs');
```

*works.* The four scopes are the payload's four segments:

| scope | the hay | what it finds |
|---|---|---|
| `all` | the payload + the command line + the tool's own description | everything the row has |
| `transcript` | what was said · what was thought | the conversation |
| `calls` | what was asked — the tool's input, **the command line**, the description | the calls |
| `outputs` | what came back | the results |

**The command line is a column, not a segment** (`in_cmd`), so `calls`
counts it in — otherwise the command that failed could never be found.
(`in_desc` is the tool's own one-line description of the call; `in_cmd`
is the command line itself.)

#### J3. The filters

```sql
SELECT src_id, kind, tool_name, ts, hits
FROM agent_search($Q2, file_filter := $FILE_PATH)
ORDER BY ts DESC, src_id, kind, tool_name;
```

```sql
SELECT count(*) AS hits
FROM agent_search($Q, since := $FROM);
```

*works.* The filters narrow the search; they never widen it.
`file_filter` matches the tool's own path (`in_file`), which is what
ctx's `--file` does — **a file reference, not proof that the write
succeeded**.

#### J4. The window around a hit

```sql
WITH ordered AS (
  SELECT src_id, kind, ts, ord,
         row_number() OVER (ORDER BY ts, ord, kind, src_id) AS pos
  FROM agent_event
  WHERE session_id = $SESSION_ID
    AND kind IN ('message', 'text', 'thinking', 'tool_call')
)
SELECT o.pos, o.src_id, o.kind, o.ts
FROM ordered o
WHERE o.pos BETWEEN (
        SELECT pos - 2 FROM ordered WHERE src_id = $SRC_ID AND kind = 'message'
      ) AND (
        SELECT pos + 2 FROM ordered WHERE src_id = $SRC_ID AND kind = 'message'
      )
ORDER BY o.pos;
```

*works.* ctx's `show event --window 3`: the rows around the one that
matched, so the agent reads the hit **in its company** — the question
that caused it and the call that followed. The order is `ts`, `ord`,
`kind`, `src_id` — the last two break the ties, so the window is the
same every time.

#### J5. One row per session

```sql
SELECT session_id, max(score) AS best_score, count(*) AS hits
FROM agent_search($Q)
GROUP BY session_id
ORDER BY best_score DESC, hits DESC, session_id
LIMIT 20;
```

*works.* A search is a list of rows; a **memory** is a list of
*conversations*. This is the shape an agent wants when it asks "has
this happened before" — the sessions that have the words, best first.

#### J6. Who was working when this file changed

```sql
SELECT f.file_path, f.version, f.ts AS changed_at,
       e.session_id, e.slug, e.tool_name, e.src_id, e.ts AS at
FROM agent_file_version f
JOIN agent_event e
  ON e.producer = f.producer
 AND e.session_id = f.session_id
 AND e.ts <= f.ts
 AND e.ts > f.ts - INTERVAL 5 MINUTE
WHERE f.file_path = $FILE_VERSION_PATH
ORDER BY f.ts DESC, e.ts DESC, e.src_id, e.kind, e.call_id
LIMIT 20;
```

*partial.* The file's own history says **when** it changed; the events
around that moment say **who was working then**. It is a window, not a
proof — the call that wrote the file is the one whose `in_file` matches
it (§D3), and the two path namespaces (§4 trap 7) have to be asked
together. This is the beginning of ctx's `blame`; the commit-level part
needs the archive (§7.1).

#### J7. The sub-agent and the call that launched it

```sql
SELECT child.session_id AS session, child.agent_id AS sub_agent,
       parent.src_id AS launch_call, parent.tool_name AS launched_by,
       parent.ts AS launched_at, child.ts AS first_word
FROM agent_event child
JOIN agent_event parent ON child.parent_call_id = parent.call_id
WHERE child.agent_id = $AGENT_ID
ORDER BY child.ts, child.src_id, child.kind, child.ord
LIMIT 50;
```

*works.* **Claude Code puts the sub-agent inside the parent's session**
— the sub-agent's rows carry the parent's `sessionId` and their own
`agentId`. So for Claude the relation to the parent session is the
session column itself, and the relation to the launching call is
`parent_call_id`. **The other three producers keep separate sessions**,
and the link between them is not in our data yet: OpenCode has it in
its own database (`session.parent_id`), Codex has it in newer rollouts
(`parent_thread_id`), and Pi does not expose it at all. So the honest
answer for those three is **unknown**, not a guess (§7.12).

---

### K — The turn: the unit memory is made of

#### K1. The turn view

```sql
SELECT producer, session_id, turn_id, span_s, calls, files
FROM agent_turn
ORDER BY calls DESC, turn_id
LIMIT 20;
```

*works.* **A turn is a group of rows, not a row** — the transcripts say
so (Claude Code's `interaction`, Codex's `turn_context.turn_id`), and one
turn holds 1 to 586 calls on this corpus. So the turn row is **derived**,
and it is a **view**: **zero bytes, never stale**.

**What it carries.** The span · the calls · the messages · the failures ·
the refusals · the tokens · **the files it touched** — an array, because
one turn often changes many files (the heaviest one here touched 40).

**Its identity is the source's.** `turn_id` is Claude Code's interaction,
Codex's `turn_context.turn_id`, OpenCode's and Pi's user-message id —
**none of them invented here**.

**What it would cost as a table**: 5,059 rows, **0.31 MB** (0.23 MB
without the file array). Measured, so the decision is easy later.

#### K2. The turn behind a hit

```sql
SELECT t.turn_id, t.span_s, t.calls, t.files,
       h.src_id, h.ts, h.snippet
FROM agent_search($Q) h
JOIN agent_turn t
  ON t.producer = h.producer
 AND t.session_id = h.session_id
 AND t.turn_id = h.turn_id
ORDER BY h.score DESC, t.calls DESC, h.src_id
LIMIT 20;
```

*works.* **A hit is a row; the memory is the turn it belongs to.** The
search finds the words, and the join says which turn said them, how long
that turn ran, what it called, and which files it touched.

#### K3. The turns that touched a file

```sql
SELECT producer, session_id, turn_id, calls, span_s, files
FROM agent_turn
WHERE list_contains(files, $FILE_PATH)
ORDER BY calls DESC, turn_id
LIMIT 20;
```

*works.* The file is in the turn's array, so the question "which turns
worked on this file" is a scan of 5,059 rows, not of 452,241.

#### K4. A day of turns

```sql
SELECT date_trunc('day', started_at) AS day,
       count(*) AS turns,
       sum(calls) AS calls,
       sum(failed) AS failed,
       sum(refused) AS refused,
       sum(input_tokens) AS input_tokens,
       sum(output_tokens) AS output_tokens
FROM agent_turn
GROUP BY 1
ORDER BY 1 DESC
LIMIT 30;
```

*works.* A day is a set of turns, and a turn carries its own cost — so
the day is a sum over turns, not over 452,241 rows.

---

## 3. The scenarios, by angle

Six angles, the ones the product is judged on. Each row is a scenario
someone will actually ask for, and the actions that answer it.

| angle | the scenario | the actions | state |
|---|---|---|---|
| **monitoring** | is the corpus growing, and where? | A1, A2, C2 | works |
| **monitoring** | is anything failing right now? | C4, C6, C7 | works |
| **monitoring** | is the latency up? | C5 | works |
| **monitoring** | is the cache still working? | C3 | works |
| **operations** | what happened in this session? | B1, B2, I2 | works |
| **operations** | why did this call fail? | B3, C6 | works |
| **operations** | what did the agent touch? | D3 | works |
| **operations** | is the collector healthy? | §7 — a collector-health table | needs |
| **audit** | what did this session cost? | C1, C2 | works |
| **audit** | what is the bill per producer/model/day? | C2, A4, C3 | works |
| **audit** | who ran this, and when? | G1, G2 | works |
| **audit** | can we show the original line? | H2 | needs |
| **audit** | can we price a model we have never seen? | §7 — `model_price` | needs |
| **security audit** | what left the machine? | G3 | partial |
| **security audit** | was a call refused, or did it fail? | C4, C6 | partial — §7.9 |
| **security audit** | did a secret appear in a prompt? | §7 — redaction before ingest | needs |
| **security audit** | who read a file that should not have been read? | D3, G1 | works |
| **tech evolution** | did the agent get better or worse at this task? | E1, E2, F1 | partial |
| **tech evolution** | did the tool definitions change? | §7 — `agent_file_version` | needs |
| **tech evolution** | did the prompt change? | §7 — `prompt_id` | needs |
| **tech evolution** | what did we learn about the model? | F2, E3 | works |
| **effectiveness** | did the task pass? | F1 + the bench verdicts | partial |
| **effectiveness** | what did a successful task cost? | F1, C1 | works |
| **effectiveness** | which agent is the better one? | E3 | works (the bench) |
| **effectiveness** | is the corpus good enough to evaluate on? | A1, A2 | works |

**Two of the six angles are fully served today, and a third where the
bench answers it.** Monitoring, operations and the "who ran what" half of
audit are answered by the table as it stands; effectiveness is answered
by the bench rather than by the index. The other three have their gaps
named, and every gap is in §7 — nothing is missing that has no design
behind it.

### 3.2 The questions, in the words they are asked

**The table above is organised by angle. This part is organised by
people.** A person does not ask "what is the cohort's p50 duration" —
they ask "did it break the tests" and "what do I re-run". So here are
the questions as they actually arrive, what it takes to answer them, and
— the part that matters — **what they still cannot answer**.

The questions are grouped by the situation they come from, because the
situation is what decides which of them a given agent will be asked.

#### The morning after

**"Yesterday's agent — did it break the tests?"**

```sql
SELECT ts, slug, session_id, tool_name, in_cmd, status,
       substr(body, 1, 300) AS body
FROM agent_event
WHERE kind = 'tool_call'
  AND ts >= $DAY AND ts < $DAY + INTERVAL 1 DAY
  AND (in_cmd LIKE '%test%' OR cmd_prog IN ('cargo', 'pytest', 'npm', 'go'))
ORDER BY ts, call_id
LIMIT 200;
```

*works.* The test runs are in the table, with their exit status. **What
it cannot answer**: whether the tests passed *before* the agent started.
The corpus has no baseline, so "it broke the tests" is a comparison
against a run the index never saw (§7.1).

**"Why did this morning cost so much?"**

§2.C2 by the hour, not by the day, over the session that dominates it.
*works* — and the first thing to check is the model mix, because a
different model is a different price (§7.2).

**"What was that session at three in the morning?"**

§2.G1 with a window. *works.* The `ts` is the moment, the `kind` says
what kind of row it was, and the `slug` says which conversation.

**"Why is this month more expensive than last month?"**

```sql
SELECT date_trunc('month', ts) AS month,
       count(DISTINCT session_id) AS sessions,
       sum(usage_input_tokens)  AS input,
       sum(usage_output_tokens) AS output,
       sum(usage_cache_read_input_tokens) AS cache_read
FROM agent_event
WHERE kind = 'message'
GROUP BY 1
ORDER BY 1 DESC
LIMIT 24;
```

*works.* **Three columns decide it**: more sessions (more work), more
input per session (the context grew), or a different model mix (the
price changed). The answer is the three of them side by side.

#### The code review

**"Who touched this file, and when?"**

§2.D3. *works.* The two path namespaces are the caveat (§2.D3).

**"I took three goes to get it right — how many did the agent try?"**

```sql
SELECT in_cmd, count(*) AS times, min(ts) AS first_ts, max(ts) AS last_ts
FROM agent_event
WHERE kind = 'tool_call' AND session_id = $SESSION_ID AND in_cmd <> ''
GROUP BY 1
HAVING count(*) > 2
ORDER BY 2 DESC, 1
LIMIT 20;
```

*works.* **This is also the loop detector**: the same command five
times is not five attempts, it is one attempt and four retries. The
table cannot tell the two apart — that is a judgement, and the numbers
are the evidence for it.

**"After it changed that file, what should I re-run?"**

```sql
WITH last_edit AS (
  SELECT max(ts) AS ts FROM agent_event
  WHERE kind = 'tool_call' AND in_file = $FILE_PATH
    AND tool_name IN ('Edit', 'Write', 'edit', 'write')
)
SELECT ts, tool_name, in_cmd, status
FROM agent_event
WHERE kind = 'tool_call' AND ts > (SELECT ts FROM last_edit)
ORDER BY ts, call_id
LIMIT 50;
```

*works.* What ran after the change — which is the short list of things
worth re-running.

**"Last time I was here, what did I do?"** — the agent asking about
its own past. §2.B1 and §2.D3 with the session of the last run in that
directory. *works.*

#### The bill

**"Which agent is the expensive one?"**

§2.F2, then the price table for the money (§7.2). *partial* — the
tokens are exact, the money needs the price.

**"Did the cache break? The context did not grow but the bill went up."**

§2.C3. *works.* If the cache read share fell while the context grew,
the cache is the story — and that is a property of the client, not of
the agent, which is exactly why it is worth a query.

**"What did this one session cost?"**

§2.C1. *works* for the tokens; the money is the price table again.

#### The incident

**"Was this my fault or the agent's?"**

```sql
WITH c AS (SELECT session_id, ts FROM agent_event
           WHERE kind = 'tool_call' AND call_id = $CALL_ID)
SELECT (SELECT ts FROM c) AS call_ts, u.ts AS the_user_said_at, u.role,
       substr(u.body, 1, 300) AS the_user_said
FROM agent_event u, c
WHERE u.kind = 'message' AND u.session_id = c.session_id
  AND u.role = 'user' AND u.ts <= c.ts
ORDER BY u.ts DESC
LIMIT 1;
```

*works, for Claude Code and Pi.* The last thing the user said before
the call is the context of the call. **What it cannot answer**: whether
the user *meant* it — the table has the words, not the intent.

**"Did anyone run rm in the production directory?"**

```sql
SELECT ts, slug, session_id, cwd, in_cmd, status
FROM agent_event
WHERE kind = 'tool_call' AND in_cmd LIKE '%rm %'
  AND cwd LIKE '%prod%'
ORDER BY ts DESC, call_id
LIMIT 50;
```

*works.* The working copy is on the row, so "the production directory"
is a predicate on `cwd`.

**"Did my key get into the transcript?"**

```sql
SELECT ts, session_id, kind,
       substr(body, 1, 200) AS hit
FROM agent_event
WHERE body LIKE '%sk-%'
ORDER BY ts DESC, src_id
LIMIT 50;
```

*partial, and the honest answer is uncomfortable.* The scan finds the
patterns you thought of; it cannot find the ones you did not. **The
table holds every payload in the clear**, so the real answer to "is my
key in there" is "it might be" — and the fix is redaction *before*
ingest (§7.3), not a better query.

**"Did it step outside the working copy?"**

```sql
SELECT ts, slug, session_id, tool_name, cwd, in_file
FROM agent_event
WHERE kind = 'tool_call' AND cwd <> '' AND in_file LIKE '/%'
  AND in_file NOT LIKE cwd || '/%'
ORDER BY ts DESC, call_id
LIMIT 50;
```

*works.* Only absolute paths are asked, because the relative ones are
relative to the working copy by definition (§2.D3).

#### The handover

**"I took over this repository — what did the last agent do?"**

§2.D3 for the files, §2.A2 for the conversations. *works.*

**"Which session ran for two hours and never stopped?"**

```sql
SELECT slug, session_id, epoch(max(ts) - min(ts)) AS span_s,
       count(*) FILTER (WHERE kind = 'tool_call') AS calls
FROM agent_event
GROUP BY slug, session_id
ORDER BY span_s DESC, session_id
LIMIT 20;
```

*works.* **And the span is not the work**: §1.5 — a session that sat
idle overnight has a long span and few calls. The two columns
together say it.

#### The choice

**"Would a different model have been better?"**

§2.E2 on one conversation, before and after the switch. *works* for
the tokens and the failures; **the quality is the bench's job** (§6),
and the table cannot say which answer was better.

**"Codex or Pi — which is cheaper?"**

§6. *works* — the bench put them on the same six tasks with the same
model, so the comparison is real: Pi burns a quarter of Codex's input
tokens.

**"Is it going in circles?"**

The repeated-command query above. *works*, with the judgement caveat
already named.

#### What an agent asks about itself

**"What did I do in this directory last time?"** — §2.D3, filtered by
`cwd` (§2.G2). *works.*

**"Why did I fail last time?"** — §2.C6 for the failure, §5.2's
recipe for the context around it. *works.*

**"How much did that cost me?"** — §2.C1. *works* for the tokens.

**These three are the reason the index exists.** A coding agent that
can read its own history stops repeating itself, and it can answer the
user's "you did this last week" without the user keeping notes.

---

## 4. The traps

Ten ways to get a wrong answer from a right table. Each one is a real
property of the data, measured on this corpus.

**1. Summing tokens over a join.** The tokens are on the message row;
the blocks share the message's `src_id`. Join first, sum second, and
every turn is counted once per block.

```sql
-- wrong: each turn counted once per block
SELECT sum(b.usage_output_tokens) FROM agent_event m
  JOIN agent_event b ON b.src_id = m.src_id;
-- right: aggregate the messages, then join if you must
SELECT sum(usage_output_tokens) FROM agent_event WHERE kind = 'message';
```

**2. `status` without `kind = 'tool_call'`.** `status` is `ok` on
the text and thinking rows (54,790 + 41,526 of them), not NULL. The
denominator becomes every row in the table.

**3. `tool_name IS NOT NULL`.** On the text and thinking rows `tool_name`
is the **empty string**, not NULL. `tool_name <> ''` is the honest
predicate, and `kind = 'tool_call'` is the better one.

**4. The session's facts have no timestamp.** The metadata lines carry no
moment of their own — a session's title and permission mode are facts
about the session, not steps in it, so they live in
`agent_session_fact` and `agent_file_version` rather than in the event
table.
NULL. A time filter silently drops the metadata — the titles, the
permission modes, the last prompts, the file snapshots.

**5. A session fact has no `src_id`.** The facts are named by
`(producer, session_id, fact)`
an empty `src_id`. Joining metadata on `src_id` pairs unrelated lines.
Identify them by `session_id` + `msg_type` instead.

**6. The sub-agent copies.** Claude Code writes the parent's lines into
every sub-agent's file. The ingest drops them (by `(session, uuid)`),
but **anything that reads the raw transcripts directly will count a
message up to eight times** — measured: $5,349 of cost where the truth
was $3,288.

**7. The two path namespaces.** Absolute from the tool inputs,
project-relative from the file snapshots. A lookup with one namespace
misses the other.

**8. `provider` is not derivable from the model.** It is empty for all
662,975 `claude_code` rows, because the source does not say. Deriving it
in SQL is how a wrong price gets charged; the mapping belongs in the
price table, with its provenance.

**9. `parent_session_id` is empty.** The OpenCode session edge is
designed and not written. A "sub-agent's own session" query that relies
on it returns nothing today.

**10. The search is a scan.** `LIKE '%x%'` over 452,241 rows cannot use
an index. It is 5–9 ms today and it is the query that will hurt first.

**11. A rejection is not a failure.** `body` on a rejected tool call
holds the rejection text — the agent's own refusal, or the permission
layer's. `status` is the verdict (`failed` / `blocked_by_user`); the
text is the evidence.

**12. A zero is not a NULL.** The `usage_*` columns are `0` on the rows
without usage, and NULL on 31 message rows. `count(usage_output_tokens)`
is not a count of priced turns.

**13. The call rows carry no model.** A Claude Code call row has
`model` NULL (only the message row has it), so a query that groups
calls by model puts every call in a group of its own. Group the
messages, or group the session (§2.F1).

**14. `duration_ms` is the round trip, not the tool's time.** §1.5 has
the table. A Claude Code call's duration is measured from the
assistant's message to the tool's answer, so it includes the model's
own output time and any pause — p95 60 s, max 17 h 47 m. OpenCode's
is the tool's own duration, and Codex's is NULL. **Never rank calls
across producers by `duration_ms`.**

**15. A tie in `ORDER BY` is not an order.** Every query in this
document has a total order, because a test that pins down an answer
needs one, and a reader who re-runs the query needs one too. `ORDER BY
failed_pct DESC` alone is not one: two tools with the same rate can
come back in either order.

---

## 5. The pseudocode

Six recipes, in the shape an agent would actually run them. The SQL is
the same as above; what the pseudocode adds is the *order* of the steps
and the *guard* on each one.

### 5.1 Cost a session

```python
def cost_of_session(db, session_id, price_table):
    """The cost of one session, by model.

    The tokens are on the message rows, so the aggregation is over
    kind='message' and never over a join.
    """
    rows = query(db, """
        SELECT model,
               sum(usage_input_tokens)  AS input,
               sum(usage_output_tokens) AS output,
               sum(usage_cache_read_input_tokens)  AS cache_read,
               sum(usage_cache_write_input_tokens) AS cache_write,
               count(*) AS turns
        FROM agent_event
        WHERE kind = 'message' AND session_id = ?
        GROUP BY model
    """, [session_id])

    total = Money(0)
    for r in rows:
        # **the price is looked up by model, and the lookup is allowed
        # to fail loudly** -- an unpriced model is a gap in the price
        # table, not a zero cost.
        p = price_table.get(r.model)
        if p is None:
            report.unpriced(model=r.model, session=session_id)
            continue
        # the cache read is priced at the read rate; the write at 1.25x
        total += p.cost(input=r.input,
                        output=r.output,
                        cache_read=r.cache_read,
                        cache_write=r.cache_write)
    return total
```

### 5.2 Reproduce a failure

```python
def reproduce_failure(db, call_id, context_turns=3):
    """Walk back from a failed tool call to the turns that caused it.

    The call row carries the result; the message row carries the model
    that asked for it; `src_parent_id` is the edge back.
    """
    call = one(db, """
        SELECT session_id, src_id, tool_name, in_cmd, in_file, in_desc,
               body, result_stderr, duration_ms, ts
        FROM agent_event
        WHERE kind = 'tool_call' AND call_id = ?
    """, [call_id])

    # **the turn that made the call** -- how a block finds its message is
    # producer-specific (AGENT-INDEX docs, invariant 8): claude_code and
    # pi carry the message's id in src_id, opencode in src_parent_id,
    # codex has no tree at all
    turn = one(db, """
        SELECT ts, role, model, usage_input_tokens,
               usage_cache_read_input_tokens,
               substr(body, 1, 2000) AS said
        FROM agent_event
        WHERE kind = 'message' AND session_id = ?
          AND (src_id = ? OR src_parent_id = ?)
        ORDER BY ts
        LIMIT 1
    """, [call.session_id, call.src_id, call.src_id])

    # **the turns before it** -- the message tree
    before = query(db, """
        SELECT ts, role, model, substr(body, 1, 1000) AS said
        FROM agent_event
        WHERE kind = 'message' AND session_id = ?
          AND ts < ?
        ORDER BY ts DESC
        LIMIT ?
    """, [call.session_id, turn.ts, context_turns])

    # **the model's own words about the failure**, if it said anything
    reaction = query(db, """
        SELECT ts, substr(body, 1, 2000) AS said
        FROM agent_event
        WHERE session_id = ? AND ts > ? AND kind = 'text'
        ORDER BY ts
        LIMIT 5
    """, [call.session_id, turn.ts])

    return {"call": call, "turn": turn, "before": before,
            "reaction": reaction}
```

### 5.3 The tree of a session

```python
def session_tree(db, session_id):
    """The whole session: the conversation, and every sub-agent under it.

    Two edges: `src_parent_id` (the message tree) and `parent_call_id`
    (the launch edge to a sub-agent). Both live in one session_id.
    """
    rows = query(db, """
        SELECT src_id, src_parent_id, agent_id, parent_call_id,
               kind, ord, tool_name, ts,
               substr(body, 1, 300) AS body
        FROM agent_event
        WHERE session_id = ?
        ORDER BY ts, ord
    """, [session_id])

    # **the launch edge names the call that started each sub-agent**
    launches = {r.parent_call_id: r for r in rows
                if r.parent_call_id and r.kind == 'tool_call'}

    by_agent = {}
    for r in rows:
        by_agent.setdefault(r.agent_id or "", []).append(r)

    return {
        "conversation": by_agent.get("", []),
        "sub_agents": {
            agent: {
                "rows": agent_rows,
                "launched_by": launches.get(agent_rows[0].parent_call_id),
            }
            for agent, agent_rows in by_agent.items() if agent
        },
    }
```

### 5.4 Compare two cohorts

```python
def compare_cohorts(db, arm_a, arm_b, since, until):
    """Two arms, one query, so the arms cannot drift apart.

    The arm is a CASE over a session attribute; the measures are the
    same columns in both groups.
    """
    return query(db, """
        SELECT CASE WHEN slug = ? THEN 'A' ELSE 'B' END AS arm,
               count(DISTINCT session_id) AS sessions,
               count(*) FILTER (WHERE kind = 'message') AS turns,
               sum(usage_output_tokens) AS output_tokens,
               count(*) FILTER (WHERE kind = 'tool_call') AS calls,
               count(*) FILTER (WHERE status = 'failed') AS failures,
               quantile_cont(duration_ms, 0.5) AS p50_ms
        FROM agent_event
        WHERE kind IN ('message', 'tool_call')
          AND ts BETWEEN ? AND ?
          AND (slug = ? OR slug = ?)
        GROUP BY 1
        ORDER BY 1
    """, [arm_a, since, until, arm_a, arm_b])
```

### 5.5 A daily report

```python
def daily_report(db, day):
    """The morning question: what happened yesterday, and what did it cost."""
    usage = query(db, """
        SELECT producer, model,
               sum(usage_input_tokens)  AS input,
               sum(usage_output_tokens) AS output,
               sum(usage_cache_read_input_tokens) AS cache_read
        FROM agent_event
        WHERE kind = 'message' AND ts >= ? AND ts < ?
        GROUP BY 1, 2
    """, [day, day + timedelta(days=1)])

    failures = query(db, """
        SELECT tool_name, count(*) AS failed
        FROM agent_event
        WHERE kind = 'tool_call' AND status = 'failed'
          AND ts >= ? AND ts < ?
        GROUP BY 1 ORDER BY 2 DESC
    """, [day, day + timedelta(days=1)])

    slowest = query(db, """
        SELECT tool_name, duration_ms, ts, substr(body, 1, 300) AS out
        FROM agent_event
        WHERE kind = 'tool_call' AND ts >= ? AND ts < ?
        ORDER BY duration_ms DESC LIMIT 10
    """, [day, day + timedelta(days=1)])

    return {"usage": usage, "failures": failures, "slowest": slowest}
```

### 5.6 Export a session as OpenTelemetry spans

```python
def export_otel(db, session_id):
    """The rows as OTel gen-ai spans.

    A message row is a span; its blocks are events; a tool call is a
    span of its own with the message as its parent. The correspondence
    is in AGENT-INDEX.md §9 -- the attributes the registry names, and
    the ones we derive.
    """
    rows = query(db, """
        SELECT src_id, src_parent_id, kind, ts, ts_result, duration_ms,
               model, provider, tool_name, call_id, status,
               usage_input_tokens, usage_output_tokens,
               usage_cache_read_input_tokens, usage_cache_write_input_tokens,
               body
        FROM agent_event
        WHERE session_id = ?
        ORDER BY ts, ord
    """, [session_id])

    spans = []
    for r in rows:
        if r.kind == "message":
            span = {
                "name": f"{r.model or 'model'} turn",
                "start": r.ts,
                "attributes": {
                    "gen_ai.system": r.producer,
                    "gen_ai.request.model": r.model,
                    "gen_ai.usage.input_tokens": r.usage_input_tokens,
                    "gen_ai.usage.output_tokens": r.usage_output_tokens,
                    "gen_ai.usage.cache_read_input_tokens":
                        r.usage_cache_read_input_tokens,
                    "gen_ai.usage.cache_creation_input_tokens":
                        r.usage_cache_write_input_tokens,
                },
            }
            spans.append(span)
        elif r.kind == "tool_call":
            spans.append({
                "name": r.tool_name,
                "start": r.ts,
                "end": r.ts_result,
                "parent": r.src_id,
                "attributes": {
                    "gen_ai.tool.name": r.tool_name,
                    "gen_ai.tool.call.id": r.call_id,
                    "error.type": "tool_error" if r.status = 'failed' else None,
                },
            })
    return spans
```

---

## 6. The bench

**The six-task bench is how the collectors were verified against their
sources**, and it is the only place today where *effectiveness* is
measured rather than proxied. It runs three agents (Codex, Pi, OpenCode)
on the same six tasks, with the same model and the same endpoint.

| task | what it asks | what the checker looks at |
|---|---|---|
| `write_read` | write a file with exact bytes, read it back | the file's content |
| `bugfix_test` | run a failing test, fix the code, run it again | the test passes |
| `count_lines` | count the lines of a file, write the number | the number is right |
| `search` | find every `TODO`, write them to a file | both matches are there |
| `refactor` | fix a bug and add a function | the assertions pass |
| `json_sum` | read a json, write the sum of its values | the sum is right |

The result of one run is one JSON: passed, seconds, exit code, and the
output tails. **The verdicts live beside the runs, not inside the index**
— a verdict is a fact about a run, and it belongs in `agent_eval` (§7),
where it can be joined to the rows of that run.

The comparison this produces is the sharpest thing the corpus has:

| agent | tasks passed | wall clock | input tokens | output tokens | tool calls |
|---|---|---|---|---|---|
| codex | 6/6 | 140 s | 350,198 | 5,440 | 24 |
| pi | 6/6 | 153 s | 25,329 | 4,140 | 35 |
| opencode | 5/6 | 377 s | 125,541 | 6,326 | 85 |

Codex and Pi both pass everything; OpenCode misses one and makes three
and a half times Codex's tool calls. Codex is the fastest and burns
fourteen times Pi's input tokens — the context it resends each turn is
the cost.

---

## 7. What is still missing

**This is the requirements half of the document.** Each item is a
scenarios-from-§3 that cannot be answered today, the piece that would
answer it, and why it is the piece.

### 7.1 Two columns that make the index point into the archive

**The gap.** H2 — "show me the original line" — is unanswerable. The
row says what happened; the bytes it came from are gone.

**The piece.** `src_path` and `line_no` on `agent_event`, about 0.7 MB on
900 thousand rows (measured). With them, every row leads back to its line
in the verbatim archive, and the archive becomes an audit trail rather
than a second copy.

**Why now.** The archive is the layer that makes the index trustworthy:
*the index may be wrong; the archive may not.* Without the two columns,
the two layers are not connected and the index is a summary.

**Issue.** mneme#488 (the archive layer).

### 7.2 `model_price` — the prices, with their provenance

**The gap.** Audit and cost cannot be turned into money: `provider` is
empty for every `claude_code` row, and no model has a price attached to
it. §C1 gives tokens; a bill needs a rate.

**The piece.** A table of prices with the model's canonical name, the
provider, the input/output/cache-read/cache-write rates, and **where the
price came from** (the provider's published price sheet, the date it was
read). The rate for a model nobody has heard of is a gap, and the lookup
must fail loudly rather than cost zero (§5.1).

**Why now.** Every cost question ends here, and every unpriced model is a
wrong number waiting to be reported.

### 7.3 Redaction before ingest

**The gap.** Security audit's sharpest question — "did a secret appear
in a prompt?" — is unanswerable, because the answer to "what was in the
payload" is "all of it, in the clear, on disk".

**The piece.** A redaction pass **before** the row is written: the
patterns that must never be stored (keys, tokens, passwords), replaced
with a stable marker, with the original kept only in the archive if the
owner asks for it.

**Why now.** It has to happen before the data lands, not after — a
redaction that runs over a table that already holds the secret has
already lost.

### 7.4 `agent_eval` — the rubrics, and the bench verdicts

**The gap.** F1 is a proxy: it counts tokens and calls, not quality.
"Which agent is better" and "did the task pass" have no home in the
table.

**The piece.** Two tables, as `AGENT-CONSOLE.md` §2.4 designs them:
`agent_eval` holds the **rubrics** (what is being judged, and by what
kind of scorer), and `agent_eval_result` holds the **scores** — a
checker's verdict (pass/fail, the bench), a rubric's grade, a human's
mark — each **a fact about a run**, keyed by the run's session and the
turn it judges. The verdict is not the log; it is a column beside it.

**Why now.** The bench already produces verdicts. They are being written
to a JSON file next to the run, and the corpus cannot answer a question
about them.

### 7.5 `agent_file_version` — one row per version of a file

**The gap.** D4 (the file's history) costs 5–7 s and expands 851,883 rows
for 3,276 files, because every snapshot carries the whole map again.

**The piece.** The table that is already designed: a row per version, a
hash, the time, and `source` — `agent` for a file the agent touched,
`declared` for a file someone asked to watch.

**Why now.** It is the difference between a 4-second question and a
scan, and it is the table that makes "what did the agent do to this
file" a join instead of a JSON expansion.

### 7.6 `prompt_id` — the prompt, by identity

**The gap.** Tech evolution's "did the prompt change?" has no answer.
The prose is in `body`, and prose is not a key. **The prompt's own id
is now a column** — `prompt_id`, the transcript's `promptId`, which is
the same id the producers publish (`prompt.id`) — but the *system*
prompt still has only its prose.

**The piece.** A content hash of the system prompt, on the message row,
so a change is a change of value rather than a change of wording.

**Why now.** It is one column and one hash, and it is what makes the
prompt a versioned thing.

### 7.7 The collector-health table

**The gap.** Operations' "is the collector healthy?" has no answer. The
index shows what arrived; it says nothing about what did not.

**The piece.** A small table of per-source state: the last run, the rows
it wrote, the sources it found, and the gaps it hit (an unreadable
transcript, a missing session, a duplicate it dropped).

**Why now.** Every other gap is a missing question. This one is a missing
*alarm* — the corpus looks fine when the collector is broken, because
the corpus is exactly what the collector managed to read.

### 7.8 The session edge (`parent_session_id`)

**The gap.** `parent_session_id` is empty for all 452,241 rows. OpenCode
gives a sub-agent its own session and hangs it under the parent session;
that edge is designed and not written.

**The piece.** Two columns on the collector's OpenCode path.

**Why now.** It is the third edge of §D2, and a query that joins on it
returns nothing — a silent empty result is worse than a missing column.

### 7.9 The rejected-call marker

**The gap.** C4 ("which tools fail?") used to mix two different things:
a call that **failed** and a call that was **refused** — by the
permission layer, or by the agent's own judgement. Both were `is_error`,
and a failure rate that counts refusals is not a failure rate.

**The piece.** **Done, and it is a column now**: `status` says `ok`,
`failed`, `blocked_by_user` or `interrupted`. The evidence is the
rejection text in the payload, and the rule that reads it is written
down in the collector.

**Why now.** Every number in C4 and C6 is currently a mixture, and the
mixture hides the thing an operator most wants to see.

### 7.10 The tool-definitions hook

**The gap.** Tech evolution's "did the tool definitions change?" has no
answer, and it is the question that decides whether a model's behaviour
changed or the *harness* did.

**The piece.** A record of the tools a session was given, taken at the
boundary where the tools are known — the same place the producer-neutral
identity is decided.

**Why now.** Without it, every "the agent got worse" claim has two
explanations and no way to choose between them.

### 7.11 The order to build them in

| # | the piece | the scenario it opens | why here |
|---|---|---|---|
| 1 | redaction before ingest | security audit | it has to be before the data lands |
| 2 | `agent_eval` + `agent_eval_result` | effectiveness | the bench already produces the verdicts |
| 3 | collector health | operations | a silent collector is the worst failure |
| 4 | `model_price` | audit | every cost query ends at the price |
| 5 | `prompt_id` | tech evolution | one column, one hash |
| 6 | `agent_file_version` | tech evolution | turns a 5–7 s question into a scan |
| 7 | the archive + `src_path`/`line_no` | audit | the layer that makes the index a source |
| 8 | the tool-definitions hook | tech evolution | separates the model from the harness |
| 9 | the rejected-call marker | security audit | one column, and it un-mixes two failure rates |

**The archive is last on purpose.** It is the largest and the least
blocking: every other gap is a missing *answer*, and the archive is the
layer that makes the answers checkable.

### 7.12 What ctx can do that we cannot (yet)

**ctx** (`ctxrs/ctx`) is the closest thing to this index that exists
today: a local, open-source index of coding agents' own transcripts,
with search, blame and a codebase graph. It is worth reading as the
other side of this design — and worth saying plainly where it is
ahead.

| the capability | ctx | we | the gap |
|---|---|---|---|
| **the producers** | 44 (Claude Code, Codex, Cursor, Pi, OpenCode, Gemini, Copilot, Warp, …) | 4 | one collector arm per producer; the shape does not change |
| **lexical search** | BM25, inverted index | a scan today, Tantivy later | the next session's work (§J1) |
| **semantic search** | local embeddings, no vector database | none | not needed while the words are the query |
| **the scopes** | `--content-scope all·transcript·calls·outputs` | the same four, as the payload's segments (§J2) | — |
| **the filters** | provider, file, since, session, terms, primary-only | the same set, as macro parameters (§J3) | — |
| **show a window** | `show event --window 3` | §J4 | — |
| **one result per session** | the search returns conversations | §J5 | — |
| **blame** | file → commit → session, with cited evidence | file → the moment → who was working (§J6) | the commit-level part needs the archive (§7.1) |
| **locate** | the source path and the cursor of a row | **nothing** — by design (§7.1) | the archive |
| **session lineage** | fork · resumed · delegated · workflow child, as provider claims | Claude's sub-agent is inside its session (§J7) | the other three producers' parent links |
| **MCP tool attribution** | exact, for Codex · Warp · Copilot | the call's own columns | ctx qualifies 3 of 44 |
| **the codebase graph** | `ctx graph` (Rust rewrite of Graphify) | none | a different product — the code, not the agents |
| **tool-output compaction** | `ctx sift` | none | a different product — the context, not the history |
| **share and archive** | a server you host, opt-in | none | — |
| **the interface** | a CLI, seven SDKs, an MCP server | **a DuckDB file and SQL** | ours is readable by anything that speaks SQL |
| **the contract** | a versioned JSON contract, seven languages | the DDL, the document, and a drift test (§9) | — |

**Three of ctx's rules we took, and one we did not.**

1. **Absence is unknown.** ctx refuses to infer a root session from
   the absence of a parent, and refuses to upgrade "unknown" to
   "unique" by similarity. We do the same (§J7).
2. **The relation is the provider's claim, not ours.** ctx's
   `session_relationship` is filled in by the provider's own adapter
   and never by the core — it will not compute a transitive closure.
3. **One hop, never two.** ctx's copied-event edges are direct
   ancestors only; a query does not walk them transitively.
4. **The one we did not take: ctx invents its own ids.** It keeps a
   `StableEntityId` of its own beside the provider's id, and cites
   with its own. **We keep only the provider's** (§1.4) — and the
   measurement says the price is real: **a derived id per row costs
   7.2 MB of the 11.6 MB** that a self-invented identity would add to
   this corpus. Our ids are the source's.

---

## 8. The performance rules

Measured on this corpus with the product's DuckDB.

| the query | the cost |
|---|---|
| A1 (the inventory) | 14.5 ms |
| A2 (the session list) | 11.7 ms |
| C1 (a session's cost) | a scan of one session's message rows |
| D4 (the file's history) | **5–7 s** — a JSON expansion over 851,883 rows |
| H1 (the substring search) | 5–9 ms — a full scan, and it will be the first to hurt |
| **J1 (the function, two words)** | **830 ms** — a scan that lowercases the payload and scores the segments |
| **J2 (one scope: calls)** | 330 ms · transcript 450 ms · outputs 290 ms |
| **J3 (with a filter)** | 440 ms |
| **K1 (the turn view)** | **17 ms** — 5,059 turns, computed on the spot |

**Three rules.**

1. **A number is a query; a list is a query with a `LIMIT`.** A number
   over both tiers is the union, never the rows pulled out to be
   counted.
2. **The `LIKE` search is a scan.** It is fine at this size and it is
   the query that will hurt first. When the full-text table arrives, the
   three columns it covers are the three the search already uses — only
   the cost changes.
3. **The memory function is a slower scan than the `LIKE`.** 830 ms
   against 5–9 ms for the same words, and the difference is the work
   the function does on top of the match: it lowercases the payload
   once per row and scores the four segments with correlated
   subqueries. **That cost is the backend's cost, not the interface's**
   — the macro's body is what Tantivy replaces (§J1).
4. **The JSON in the open column is not free.** Reading the file
   snapshots costs 5–7 s today, and the fix is a table, not a faster
   query (§7.5).

---

## 9. The tests

**Every query in this document is a test.** The queries live in
`service/tests/agent_index/`, and they are run against a fixture — not
the real corpus, because a test cannot depend on somebody else's
transcripts.

```bash
scripts/agent-index-tests.sh                             # the whole suite
scripts/agent-index-tests.sh --corpus /path/agent.duckdb  # and the real corpus
```

| file | what it holds |
|---|---|
| `00-schema.slt` | the table, as the collector declares it |
| `10-fixture.slt` | **nineteen rows** with the shapes of the real corpus |
| `20-actions.slt` | **every query in this document**, with its answer |
| `scripts/agent-memory.sql` | **the memory function** — installed into the fixture before the queries run |
| `scripts/agent-turn.sql` | **the turn view** — a derived row per turn, installed the same way |
| `30-traps.slt` | the wrong query and the right one, side by side |

**The fixture is not a random sample — it is the shapes that break
queries.** It carries every property this document warns about, on
purpose: the tokens on the message row only, the result folded into the
call, `tool_name` the empty string on the text rows, `status` `ok`
rather than null there, a call the user refused marked apart from a
call that failed, the metadata rows with no timestamp and one
with no `src_id`, a call row carrying the message's `src_id`, an
OpenCode call carrying the part's own id instead, a Codex turn that
only called tools with no assistant message, a sub-agent hanging off
the call that launched it, and two conversations so the cohort queries
have two arms.

**Three things keep the document and the tests from drifting.**

1. `service/tests/agent_index_ddl.rs` reads the `DDL` constant out of
   the collector and fails the build if the test schema has drifted
   away from it.
2. `service/tests/agent_index_doc.rs` reads this document and fails the
   build if a query here is not in the test file — **so a query
   without a test is a build failure, not a habit to remember.**
3. Every query has a **total order**, because a test that pins down an
   answer needs one.

**The tests found three things the document had wrong**, and all three
are fixed here: the "verdict of a run" query grouped the calls and the
messages separately (the call rows carry no model, §4 trap 13); the
"read a session as a transcript" query took the *block's* kind as the
speaker instead of the message's role; and five of the queries had an
`ORDER BY` that was not a total order.

---

## 10. What an agent should not do

- **Do not derive `provider` from the model name.** It is empty because
  the source does not say. The price table carries the mapping, with its
  provenance.
- **Do not count tokens over a join.** The tokens are on the message
  row.
- **Do not treat `status` as a tool predicate.** It is `ok` on every
  text and thinking row, so filter on `kind = 'tool_call'` too.
- **Do not report an unpriced model as free.** A missing price is a gap
  in the price table.
- **Do not read the raw transcripts and count them yourself.** Claude
  Code copies the parent's lines into every sub-agent's file; the raw
  count is up to eight times the truth.
- **Do not query the metadata rows by time.** They have no timestamp.
- **Do not answer "show me the original line" from this table.** It
  cannot; that is §7.1.

---

## 11. Where this document ends

The table is designed (`AGENT-INDEX.md`). The product around it is
designed (`AGENT-CONSOLE.md`). This document is the list of things an
agent can do with it, and the list of things it cannot do yet.

**Fifty-seven actions, twenty-three scenarios by angle, and twenty more
questions in the words people ask them — six angles, two of them
(monitoring, operations) fully served today, and a third
(effectiveness) served where the bench answers it.** The other three
have their gaps named, priced and ordered in §7. Ten of the pieces are
designs that already exist; one of them (`agent_eval_result`) is a
table the bench is already filling, on the side, in JSON files, where
nothing can join to it.

**And every query here is a test** — 65 of them, each with its answer
written down, and a build failure if the document and the tests stop
agreeing.
