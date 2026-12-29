# The agent console — audit, cost, evaluation, history

**What this is.** A local ledger of what the coding agents on this machine
actually did, and the three things you want to ask it: *what did it cost*,
*was it any good*, and *what happened last month*.

**It is one table and seven small ones.** The big one — `agent_event`, one
row per message, block, tool call and metadata line of every transcript
Claude Code, Codex, OpenCode and Pi wrote — is designed in
[AGENT-INDEX.md](./AGENT-INDEX.md). This document is the product around it:
the other tables, the ingestion, the compression, and the three pillars.

**Everything here is measured or read from source.** The numbers in §7 come
from this machine; the survey in §9 is what the existing tools do and what
they leave undone.

---

## 1. The gap this fills

Three families of tools exist, and they never meet.

| family | what it does | where its data lives | what it cannot do |
|---|---|---|---|
| **the money tools** — ccusage and its family | read local transcripts and add up tokens against a price table | no store of its own; re-reads the JSONL every time | no audit, no history, no evaluation |
| **the audit tools** — agit, akmon, Ithilien | append-only, hash-chained, signed event logs of what ran | their own JSONL, one per session | no cost, no query language, no compression story |
| **the viewers** — agentsview, claude-view, Wake, omnilogue | browse and search sessions | uncompressed SQLite copies, or the raw JSONL re-parsed per query | no evaluation, no unified file history, no tiering |

**Three findings from reading those sources** (details in §9):

1. **Nobody stores transcripts column-wise and compressed.** Every viewer
   either copies the text into an uncompressed SQLite table or re-parses
   the JSONL on every query. Not one of them uses Parquet, zstd, or a
   column store.
2. **Nobody evaluates the runs that already happened.** Every trajectory
   evaluator either drives the agent itself, uploads to a hosted platform,
   or needs a gold reference trajectory that real work never has.
3. **Nobody has a unified file-version history.** One project reads Claude
   Code's `file-history`; nobody reads OpenCode's snapshot store, and
   nobody joins either with Codex's and Pi's in-command edits.

**So: one compressed store, four agents, three pillars, one query language.**
The product is the sumimi console reading one table, plus a pricing table, a
file-version table, an artifact table, and two evaluation tables.

---

## 2. The tables

### 2.1 `agent_event` — the big one

Designed in AGENT-INDEX.md §2. Measured on this machine: **911,792 rows,
121.3 MB of Parquet (17.0x of 2.05 GB of raw JSONL)**, queries 1–15 ms.

It holds four producers' rows side by side:

| producer | build | rows |
|---|---|---|
| `claude_code` | 2.1.138 | 911,470 |
| `codex` | 0.180.0 | 149 |
| `opencode` | 1.19.6 | 100 |
| `pi` | 0.73.1 | 73 |

### 2.2 `agent_file_version` — the file's history

A file's versions, across agents. The grain is a version of a file, which
is why it is not folded into `agent_event` (folding it costs 48x).

```sql
CREATE TABLE agent_file_version (
    version_id   BIGINT,
    path         VARCHAR,      -- the path as it was recorded
    path_kind    VARCHAR,      -- absolute | project-relative
    version      BIGINT,       -- v1, v2, ...
    content      VARCHAR,      -- the content at that version
    content_sha  VARCHAR,      -- sha256 of the content
    taken_at     TIMESTAMP,
    source       VARCHAR,      -- agent (the agent touched it) | declared
    origin       VARCHAR,      -- claude_file_history | opencode_snapshot | agent_edit
    origin_id    VARCHAR       -- the source's own id (backup id, git blob)
);
```

**Where the versions come from, per agent:**

| agent | the store | how the path is recovered |
|---|---|---|
| Claude Code | `~/.claude/file-history/<session>/<backup-id>@v<N>` | the transcript's `file-history-snapshot` lines carry the relative path and the backup id |
| OpenCode | `~/.local/share/opencode/snapshot/<project>/<hash>` — a **git object store** | `git ls-tree` inside the snapshot repo |
| Codex | no store — the edits are in the command | the tool call's `apply_patch` text |
| Pi | no store — the edits are in the command | the tool call's `old_string` / `new_string` |

**Measured on this machine** (Claude Code's file-history): 20,424 versions
across 115 sessions, **296.3 MB of content**. See §7 for what that costs
once it is in the table.

### 2.3 `agent_artifact` — what the agent intended

The agent's own side stores, which no transcript carries:

| `artifact_kind` | from | what it holds |
|---|---|---|
| `task` | Claude Code `~/.claude/tasks/<session>/<n>.json` | subject, description, status, `blockedBy` |
| `todo` | Claude Code `~/.claude/todos/<session>-agent-<id>.json` | the todo list |
| `plan` | Claude Code `~/.claude/plans/` | the plan file |
| `prompt` | Claude Code `~/.claude/history.jsonl` | what the human typed, when |
| `shell_env` | Claude Code `~/.claude/shell-snapshots/` | the environment the shell had |
| `permission` | OpenCode `permission` table | what the agent was allowed to do |
| `world_state` | Codex `world_state` lines | the environment's state |

```sql
CREATE TABLE agent_artifact (
    session_id  VARCHAR,
    agent_id    VARCHAR,
    artifact_kind VARCHAR,
    artifact_id VARCHAR,
    taken_at    TIMESTAMP,
    payload     VARCHAR       -- json
);
```

**Why it matters:** the task list is the agent's *intent*, and the
transcript is the *execution*. Evaluation needs both — "did it do what it
planned" is a question about two tables.

### 2.4 `model_price` — the prices, with their provenance

```sql
CREATE TABLE model_price (
    price_id     VARCHAR,      -- the snapshot's identity
    provider     VARCHAR,      -- anthropic | openai | azure_ai | zai | ...
    model        VARCHAR,
    input_per_token        DOUBLE,
    output_per_token       DOUBLE,
    cache_read_per_token   DOUBLE,
    cache_write_per_token  DOUBLE,
    reasoning_per_token    DOUBLE,
    effective_from TIMESTAMP,  -- when this price started
    effective_to   TIMESTAMP,  -- when it ended
    source       VARCHAR,      -- litellm:<revision> | manual | gateway
    fetched_at   TIMESTAMP,
    confidence   VARCHAR       -- exact | alias | estimated | unpriced
);
```

**Three things this table has that the existing tools do not** (read from
their sources, §9):

1. **The provider is part of the key.** The same model name has up to six
   different prices depending on who serves it: `MiniMax-M3.1-Flash` is
   1.125e-7 per input token at one gateway and 3e-7 at another. A price
   table keyed on the model alone is wrong.
2. **Prices have a date.** A model that changed price must not rewrite the
   cost of an old session. One of the money tools already has this
   (`ccusage`'s price schedule); the rest do not.
3. **The price's own provenance is a row.** `source` and `fetched_at` mean
   a cost can be recomputed — or disputed — later. The money tools fetch
   from a moving branch, keep no snapshot id, and record no timestamp.

**The missing-price state is a first-class outcome.** Measured on this
machine: **most of the corpus's models have no bare-name entry** in
LiteLLM's table (7,940 model keys, 6.8 MB, updated daily). `MiniMax-M3`,
`glm-5` and `GLM-4.5-Air` are only there under provider prefixes. So the
lookup is: exact `(provider, model)` → alias → fuzzy → **unpriced**, and
the last one is a *flagged* result, never a silent zero. A dashboard that
shows "$0" for 97.8% of your tokens is worse than one that says "no price".

**And the owner can override.** The gateway this machine uses has its own
prices, which no public table knows. `source = 'manual'` rows win.

### 2.5 `agent_cost_daily` — the rollup

```sql
CREATE TABLE agent_cost_daily (
    day         DATE,
    producer    VARCHAR,
    provider    VARCHAR,
    model       VARCHAR,
    project     VARCHAR,
    msgs        BIGINT,
    tool_calls  BIGINT,
    failures    BIGINT,
    input_tokens  BIGINT,
    output_tokens BIGINT,
    cache_read_tokens  BIGINT,
    cache_write_tokens BIGINT,
    cost        DOUBLE,
    priced      BOOLEAN,   -- false when the price was missing
    price_id    VARCHAR    -- the price row used, so the number is reproducible
);
```

**One row per day per producer per model per project.** It is small (a few
thousand rows a year) and it is what the dashboards read. The cost is
computed **at ingest**, from the token columns and the price row that
applies on that day, and the price row's id is stored with it — so the
number on the dashboard can be traced back to the price that produced it.

### 2.6 `agent_eval` and `agent_eval_result` — the scores

```sql
CREATE TABLE agent_eval (
    eval_id      VARCHAR,
    name         VARCHAR,
    cohort       VARCHAR,      -- the SQL that selects what to score
    scorer_kind  VARCHAR,      -- sql | rule | llm
    scorer_spec  VARCHAR,      -- json: the query, the rule, the prompt
    scorer_version VARCHAR,
    created_at   TIMESTAMP
);

CREATE TABLE agent_eval_result (
    eval_id      VARCHAR,
    target_kind  VARCHAR,      -- session | session_set | file_version
    target_id    VARCHAR,
    score        DOUBLE,
    label        VARCHAR,
    explanation  VARCHAR,
    detail       VARCHAR,      -- json
    evaluated_at TIMESTAMP,
    evaluator    VARCHAR       -- the model that judged, or 'sql'
);
```

**The two ideas every evaluation platform converges on** (read from their
sources): a score is `{name, value, label, explanation}`, and a score
attaches to a run id rather than to the log. Both are kept.

**The third idea is ours:** **the scorer is a row, not code.** A scorer is
a SQL query over `agent_event` (or a rule, or an LLM prompt), so it can be
shipped, versioned, re-run, and compared — without shipping a Python
package. The platforms' scorers are registered functions, so an offline
product cannot offer scorers it does not have the code for.

### 2.7 `agent_shard_manifest` — the tamper-evidence

```sql
CREATE TABLE agent_shard_manifest (
    shard_path   VARCHAR,
    row_count    BIGINT,
    byte_size    BIGINT,
    sha256       VARCHAR,
    schema_version INTEGER,
    written_at   TIMESTAMP,
    prev_manifest_sha VARCHAR  -- the chain, one link per shard
);
```

**One row per sealed shard, not per event row.** §7 measures why: a
per-row hash chain costs **29.2 MB** on the corpus — a quarter of the
store — and buys the same proof at the shard level for 64 bytes a shard.

### 2.8 What is not a table

- **A manifest of transcripts.** Every line becomes a row; there is nothing
  to account for, and the manifest would be as big as the table it audits.
- **The tokens.** They are on the message rows; a separate usage table
  would count them twice.
- **The file contents inside the event rows.** The content is in
  `agent_file_version`; the event row points at it by path and version.

---

## 3. Ingestion

**One pipeline, four adapters, one writer.**

```
Claude Code JSONL ─┐
Codex rollout JSONL ─┤
Pi session JSONL ───┼──► parse ──► normalise ──► agent_event ──► Parquet (zstd 22)
OpenCode SQLite ────┘      │            │              │
                           │            │              └──► daily rollup ──► agent_cost_daily
                           │            │
                           │            ├──► file versions ──► agent_file_version
                           │            ├──► artifacts ──────► agent_artifact
                           │            └──► prices ─────────► model_price
                           │
                           └──► the source's own side stores (file-history, tasks, todos, snapshots)
```

**The adapters are the only per-agent code.** Everything downstream is
shared: the table, the queries, the compression, the console.

### 3.1 What each adapter has to know

| | Claude Code | Codex | Pi | OpenCode |
|---|---|---|---|---|
| the store | JSONL | JSONL | JSONL | SQLite |
| the tree | the message's parent | **none** | the entry's parent | the session's parent |
| the call id | `tool_use.id` | `call_id` | the block's `id` | the part's `callID` |
| where the result is | another block | another item | another message | the same part |
| where the tokens are | `message.usage` | `token_usage_record.usage` | the assistant's `usage` | the message's `tokens` |
| where the model is | the message | `turn_context` | the message | the message |
| what repeats | `toolUseResult` | the `event_msg` stream | — | — |

Each row of that table is measured, not assumed — AGENT-INDEX.md §10 has
the rules with the real transcripts beside them.

### 3.2 Incremental, not re-read

The viewers re-parse everything on every query (that is why they are
simple, and why they get slow). The ledger records **what it has already
read** and only reads the delta:

```sql
CREATE TABLE agent_source_cursor (
    source_path  VARCHAR,
    producer     VARCHAR,
    byte_offset  BIGINT,     -- where we stopped
    mtime        BIGINT,
    size         BIGINT,
    last_row     BIGINT,
    read_at      TIMESTAMP
);
```

One of the existing tools has this shape and is worth copying
(`claude-usage`'s `processed_files` table: path, mtime, lines, size).

### 3.3 The provenance columns

The audit question "who ran this" is not answered by the transcripts. The
ingest records what the transcripts do not:

```sql
CREATE TABLE agent_run_context (
    session_id   VARCHAR,
    host         VARCHAR,
    os_user      VARCHAR,
    repo_path    VARCHAR,
    git_branch   VARCHAR,
    git_head     VARCHAR,
    ingested_at  TIMESTAMP,
    collector_version VARCHAR
);
```

**None of the existing audit tools record this** — their keys are session
ids only. A ledger that cannot say which machine and which checkout a run
happened in cannot answer an audit question.

### 3.4 The tool boundary is the honest place

One of the surveyed tools (atuin) records commands with a **hook**, at the
moment the tool runs, rather than re-deriving them from the transcript
afterwards. That is the more honest place: a transcript is a report about
what happened, written by the thing that did it, and it can be incomplete
or edited. A hook sees the call.

So the ledger has two inputs, and says which is which:

- **the transcripts** (what the agent wrote down), and
- **the tool boundary** (what actually ran) — where the agent supports a
  hook (Claude Code, Codex, OpenCode and Pi all do).

Every row carries `evidence` (`transcript` | `hook` | `both`). When the two
disagree, that disagreement is itself a finding.

---

## 4. Pillar one — audit, price, usage

### 4.1 What it answers

| the question | the query |
|---|---|
| what did this machine spend this month? | `SELECT day, producer, sum(cost) FROM agent_cost_daily GROUP BY 1, 2` |
| what did the session cost, by model? | `SELECT model, sum(...) FROM agent_event WHERE kind='message' AND session_id=$S GROUP BY 1` × the price table |
| which model is expensive here? | `ORDER BY cost DESC` over the daily rollup |
| what ran, when, and who was it? | `agent_event` ⋈ `agent_run_context` |
| what did the agent change on disk? | `agent_file_version` where `source='agent'` |
| did anything change after the fact? | verify the manifest chain; compare the shard's sha256 |
| which tokens had no price? | `WHERE priced = false` — the number is missing, and that is the report |

### 4.2 The cost of the corpus, measured

The corpus on this machine is 26 days of real usage. Priced against
LiteLLM's table with the best available alias:

| model | input | output | cache read | total |
|---|---|---|---|---|
| `MiniMax-M3` | $422.39 | $294.62 | $4,519.59 | **$5,236.61** |
| `MiniMax-M3.1-Flash` | $45.09 | $25.52 | $210.88 | **$281.49** |
| `glm-5` | $31.36 | $28.03 | $196.05 | **$255.45** |
| `MiniMax-M4` | $25.80 | $11.25 | $37.67 | **$74.72** |
| `GLM-4.5-Air` | $0.04 | $0.02 | $0.00 | **$0.06** |
| | | | | **$5,848.32** |

**About $6,750 a month at list prices.** Two things that number says:

- **Cache reads are 97.8% of the tokens and 84.9% of the money.** A cost
  view that does not break out the cache tiers is useless.
- **This is a list price, not this machine's price.** The gateway it uses
  has its own, which no public table knows — hence the manual override row.

### 4.3 The audit story

The three existing audit tools all do the same thing: a hash chain over
append-only records, a signature over the head, and a verifier. Copy that
shape. Change one thing: **the chain is over shards, not rows** (§7
measures why).

```
shard-0001.parquet  sha256 = 4f2c…    prev = (genesis)
shard-0002.parquet  sha256 = a91d…    prev = 4f2c…
manifest.json       sha256 = 77be…    prev = a91d…   ← signed (Ed25519), committed to Git
```

**Git is the notary.** The manifest is small enough to commit, and Git's
history is the external timestamp the chain lacks. That was the earlier
decision, and the measurement below confirms it is also the cheap one.

### 4.4 What the money tools do that we copy

- **The five-hour block window.** Some providers bill in windows; a
  dashboard that shows "the most expensive session" without the window
  hides the thing that actually cost.
- **The `missing_pricing` flag.** A cost of zero is a claim; a cost of
  "unknown" is a fact.
- **The price schedule.** Prices have a date.

### 4.5 What we do not copy

- Fetching the price table from a **moving branch**. Lock a revision, keep
  the snapshot id in the row.
- A hard-coded price table with a default fallback for unknown models —
  that computes a wrong number confidently.

---

## 5. Pillar two — agent evaluation

### 5.1 The gap

Every surveyed evaluator either **drives** the agent (inspect_ai,
agentevals), **uploads** to a hosted platform (LangSmith, Langfuse, Phoenix,
Opik, Weave), or needs a **gold reference trajectory** that real work never
has. **None of them scores the runs that already happened on your machine.**
That is the product.

### 5.2 The metrics, and how each is computed here

The names below are the ones that recur across the surveyed tools; the
computation is ours, over one table.

| metric | how it is computed here |
|---|---|
| task success | a rule over the transcript (did the test command pass at the end?) — `agent_eval.scorer_kind='rule'` |
| tool-call accuracy | `tool_call` rows vs the expected sequence — sequence alignment × argument match (Ragas' shape) |
| tool-name F1 | precision/recall over the tool names of the session |
| steps / step efficiency | `count(*) WHERE kind='tool_call'` vs the tool's own optimum (`min(1, optimal/actual)`) |
| failure rate | `WHERE is_error` over the tool calls — **this is the one that is free**: the failure is already on the call row |
| retries | the same tool with the same arguments, more than once |
| hallucinated tool use | calls to a tool that never appears in the agent's tool list |
| loop detection | identical tool + identical arguments, repeated (DeepEval's `agent_loop_detection`) |
| cost | from §4, joined by session |
| latency | `duration_ms` per call; the model's own turn time from `ts` |
| **handoff correctness** | **not found in any surveyed tool** — for a sub-agent, did it do what the parent's call asked? We have both sides of that edge (`parent_call_id`), so we can compare the call's arguments with the sub-agent's first message |
| **plan adherence** | the `task` artifacts (§2.3) vs what actually happened — also not in any surveyed tool |

### 5.3 Three kinds of scorer, one table

| kind | what it is | example |
|---|---|---|
| `sql` | a query over `agent_event` | "the failure rate of this session" |
| `rule` | a predicate over rows (no model) | "the agent edited a file it never read" |
| `llm` | a prompt plus the model's answer | "did this trajectory achieve the goal?" |

**The last one is the one every platform has, and the one that needs a
home here.** It must record the judge model, the prompt version and the
raw verdict, so a score can be re-examined later — the same discipline the
ledger applies to prices.

### 5.4 Scores are data about a log

The platforms' best idea: a score is not part of the log, it is data
*about* the log, attached to a run id, re-runnable, with a history of
edits. `agent_eval_result` is that, and the log stays append-only.

### 5.5 The export path

The table already carries the OTel correspondence (AGENT-INDEX.md §9), so
the runs can be exported as spans and scored by an external tool if the
owner wants one:

- a session → `gen_ai.invoke_agent.internal` span,
- a message row → `gen_ai.client.inference` span,
- a tool call row → `gen_ai.execute_tool` span,
- **a score → the `gen_ai.evaluation.result` event**, which is the
  standard's own way of attaching an offline score to a span.

That means the ledger is not a closed world: it exports into the standard,
and the standard's tools can read it.

---

## 6. Pillar three — history

### 6.1 What "history" means here

Four layers, each of which a viewer gets right or wrong:

| layer | the question | the source |
|---|---|---|
| the runs | what happened, when, in which session | `agent_event` |
| the words | what was said and thought | `agent_event`'s text columns, full-text search |
| the files | what changed on disk, in which version | `agent_file_version` |
| the intent | what the agent meant to do | `agent_artifact` |

**The files layer is the one nobody does across agents.** One project reads
Claude Code's `file-history`; nobody reads OpenCode's snapshot store; and
nobody joins either with the edits Codex and Pi recorded in their commands.
A single "this file, every version, every agent, every session" view is
unclaimed.

### 6.2 Search, and the Chinese problem

Full-text search over 121 MB of Parquet is a solved problem — but **not for
Chinese in FTS5**, where `unicode61` treats a run of Han characters as one
token. The surveyed tools each solved it separately: one uses a jieba
extension, one uses trigram plus a separate bigram index for two-character
words, one uses a loadable extension. **We do not have to choose**: the
cold shards are Parquet, and the search path is DuckDB — so the question
is which index to build over the Parquet, not which SQLite extension to
load. Two indexes (trigram for ≥3 characters, bigram for 2) over the same
shards, plus the existing `unicode61` for code.

### 6.3 The retention warning

One of the surveyed tools reads the agent's own `cleanupPeriodDays` and
warns **before** Claude Code silently deletes the transcripts. Measured on
this machine: nothing is older than 60 days, and the file-history is
pruned on the same clock. **The ledger is the archive** — it is the only
copy that survives — and the console must say so, loudly, before the
source disappears.

### 6.4 What is left behind

One tool has a feature worth stealing by name: **"left behind"** — the
scratchpads, worktrees and global installs an agent created. That is
answerable from the ledger: the paths in the tool calls, plus the file
versions.

### 6.5 The history surfaces

- a session list with the project, the model, the cost, the failure count;
- the message tree of a session, with the sub-agents hanging off the calls
  that launched them;
- a file's history: every version, every agent, with the diff;
- a search across everything, with the Chinese path;
- a timeline: what ran, when, how long, what it cost.

---

## 7. Compression

**These are the knobs, and what each one buys on this machine's real data.**

| the knob | the effect |
|---|---|
| Parquet instead of JSONL or SQLite | 2.05 GB → **121.3 MB (17.0x)** |
| `COMPRESSION_LEVEL 22` instead of the default 1 | **48% smaller** than level 1 on the same rows |
| `ROW_GROUP_SIZE 4000000` | with the level above |
| `PARQUET_VERSION 'v2'` | with the level above |
| **ordering** | see below — the one that is free |
| **no content-addressing** | measured worse, twice |

### 7.1 Ordering beats deduplication

The file-history table is the case where it matters, and the result is
clear:

| layout of the same 296.3 MB | size | ratio |
|---|---|---|
| flat, natural order | 11.2 MB | 26.4x |
| **flat, ordered by (file, version)** | **7.6 MB** | **39.1x** |
| content-addressed (9,092 distinct blobs) + a refs table | 9.1 MB + 0.38 MB | 31.2x |

**Sorting the versions of a file next to each other is worth 32%**, because
zstd's window then sees the shared prefix — the "diff" is compressed for
free, and no second table is needed. **Deduplication by content hash is
worse than sorting**, and costs a join to read back.

**For the event table, ordering buys nothing** — measured: 121.44 MB in
insertion order against 121.94 MB sorted by session (+0.4%). The insertion
order is already session-adjacent, because the collector reads each file
in order. So: do not sort the events; do sort the file versions.

### 7.2 Tamper-evidence is where the bytes go

| | size | note |
|---|---|---|
| the event table | 121.3 MB | |
| **+ two 32-char hash columns per row** (a row-level chain) | **+29.2 MB (+24%)** | 911,792 rows × 2 × 32 bytes, incompressible |
| a per-shard manifest | 64 bytes a shard | ~10 shards a year |

**A per-row chain costs a quarter of the store and proves the same thing
at shard granularity.** So: one hash per shard, the chain over shards, and
the head signed and committed to Git. The earlier decision (per-shard
SHA-256 + manifest + manifest in Git) is also the cheap one, and now it is
measured rather than preferred.

### 7.3 The tiering

Hot and cold, split by **whether the row has text** — measured on the
transcripts: structure 32.5 MB (62.2x) and text 62.1 MB. The hot tier is
the recent window in DuckDB; the cold tier is sealed Parquet shards.

**The cold writer does not set the compression level yet** — `cold.rs`'s
two COPY statements use `COMPRESSION ZSTD` only, which is level 1. Adding
`COMPRESSION_LEVEL 22`, `ROW_GROUP_SIZE 4000000` and `PARQUET_VERSION 'v2'`
is a three-line change that is worth **48%** on every cold shard. That is
the first thing to fix in the product code.

### 7.4 What we refuse to do

- **No diff storage.** zstd plus ordering already compresses the
  differences; a diff column would be a second representation to keep
  consistent.
- **No content-addressed blob tables.** Measured worse, twice.
- **No verbatim copies of the source lines.** That cost +247–329 MB in the
  earlier measurement and bought nothing the columns do not already say.

### 7.5 The price table is tiny, and it is not the problem

LiteLLM's table is 6.8 MB and 7,940 model keys, and it changes daily. The
product does **not** vendor it: it keeps a **snapshot of the entries it
uses**, keyed by `(provider, model)`, with the revision it came from. The
snapshot is a few hundred rows; the revision id is what makes the cost
reproducible.

---

## 8. The surfaces

### 8.1 The console

The sumimi front end is one framework-free `js/sumimi-app.js` served from
`js_dir` — so this is pages, not a new front-end pipeline. Seven pages:

| page | what it is |
|---|---|
| **Today** | runs, cost, tokens, failures, by agent and model |
| **Sessions** | the list, the filters, the tree, the sub-agents |
| **Cost** | by day, project, model, agent; the price table; the unpriced |
| **Audit** | what ran, what changed, the manifest, the verification |
| **Eval** | the rubrics, the scores, the comparison between cohorts |
| **Files** | a file's versions across every agent |
| **Search** | everything, with the Chinese path |

### 8.2 The agent-facing tools

The MCP server exists (stdio, three tools) — this is **more tools on the
same server**, not a new one: search the ledger, what did this session
cost, what did this session change, score this session against a rubric.
The product is agent-native: the ledger is the thing an agent asks.

### 8.3 The SQL is the interface

Every page and every tool is a query over the tables. The console is a
thin layer over DuckDB; the console can be replaced and the data still
answers.

---

## 9. What the existing tools do — the survey

Read from source, not from the READMEs. Full detail in the issue that
accompanies this document; the short form:

| project | what it does | what we take | what we do not |
|---|---|---|---|
| **ccusage** | reads 20 agents' logs, adds up tokens against LiteLLM's table | the price resolver's layers (exact → alias → fuzzy → unpriced), the price schedule, the block window | fetching prices from a moving branch; no price provenance; re-reading everything every run |
| **agit / akmon / Ithilien** | append-only hash-chained, signed session logs | the chain shape, the head hash for truncation detection, redaction before ingest | the per-row chain (§7.2 measures why we use shards) |
| **atuin** | shell history, now with agent hooks | **the tool boundary** — record commands as they run, not after | — |
| **claude-usage** | SQLite with a `processed_files` table | the incremental cursor (§3.2) | — |
| **agentsview / claude-view / Wake / omnilogue** | browse and search sessions | the file-history diff; the CJK bigram side-index; the retention warning; "left behind"; strip-images | uncompressed SQLite copies; re-parsing per query |
| **inspect_ai / promptfoo / Ragas / DeepEval** | evaluate trajectories | the score shape, the trajectory metrics, the span-forest model, `gen_ai.evaluation.result` | driving the agent; needing a gold trajectory; scorers as code |
| **Langfuse / Phoenix / Opik / Weave** | hosted trajectory platforms | the score-attaches-to-a-run model | the hosted part |

**The four gaps, stated plainly:**

1. No unified event store: the money tools and the audit tools keep
   separate copies.
2. No price provenance: nothing records which price table produced a cost.
3. No "who": no tool records the machine, the user, the repo, the branch.
4. No file-change evidence: no tool makes "what did the agent change"
   a verifiable artifact.

---

## 10. The build order

| step | what it is | why it is here |
|---|---|---|
| 1 | the `agent_event` collector for the four agents | done, in the experiment |
| 2 | the cold writer's compression level (`cold.rs`) | three lines, worth 48% on every shard |
| 3 | `model_price` + the cost rollup + the cost page | the first pillar, and the numbers are already measurable |
| 4 | `agent_file_version` (the two stores that exist) | the history layer nobody has |
| 5 | `agent_artifact` | intent, for evaluation |
| 6 | the manifest + the signer | the audit pillar, at shard granularity |
| 7 | `agent_eval` + the SQL scorers | the evaluation pillar, without shipping code |
| 8 | the export to OTel spans | the interop, and the way scores leave |
| 9 | the console pages | the surface, once the data answers |
| 10 | the MCP tools | the agent-facing surface |

**What is deliberately not in this list:** a vector store (the search is
lexical, and a vector index costs more than it earns on a local corpus),
a hosted component (the product is local-first, and the transcripts are
private), and a diff store (§7.4).

---

## 11. The numbers, in one place

| | measured on this machine |
|---|---|
| the corpus | 630 Claude Code transcripts + 4 Pi + 3 OpenCode + 3 Codex rollouts, 2.05 GB of JSONL |
| the event table | **911,792 rows · 121.3 MB of Parquet (17.0x)** |
| queries | 1–15 ms |
| the file-history table | 20,424 versions · 296.3 MB raw → **7.6 MB (39.1x)** when ordered |
| the cost of the corpus | **$5,848.32** for 26 days at list prices (~$6,750 a month) |
| the price table | 7,940 model keys, 6.8 MB, updated daily — most of our models have no bare-name entry |
| the row-hash chain | **+29.2 MB (+24%)** — which is why the chain is over shards |
| the four agents | one table, four producers, one set of questions |
