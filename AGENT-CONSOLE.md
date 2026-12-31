# The agent console — audit, cost, evaluation, history

**What this is.** A local ledger of what the coding agents on this machine
actually did, and the three things you want to ask it: *what did it cost*,
*was it any good*, and *what happened last month*.

**It is one table and two more.** The big one — `agent_event`, one row per message, block, tool
call and metadata line of every transcript Claude Code, Codex, OpenCode and
Pi wrote — is designed in [AGENT-INDEX.md](./AGENT-INDEX.md). This document
is the product around it: the other tables, the ingestion, the compression,
and the three pillars.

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
The product is the sumimi console reading one table, plus a session table, a
price table, a file-version table, and a rubric table.

---

## 2. The tables

**Three tables, and three things that are not tables.** The point of this
section is to be honest about which is which: what has to be *collected*
(because the source will be deleted), what can be *computed* (so it must
not be a table), and what belongs to the *collector* rather than to the
archive.

| | what it is | collected or computed | size on this machine |
|---|---|---|---|
| `agent_event` | the runs: every message, block, call, artifact and metadata line | **collected** | 658,796 rows · 119.3 MB |
| `agent_file_version` | a file's versions | **collected** (the source is pruned) | 20,424 rows · 7.6 MB compressed |
| `model_price` | the prices, with their date and their source | **collected** (from outside) | a few hundred rows |
| `agent_eval` | the rubrics | **authored** | a handful |
| the cost daily | the cost rollup | **computed** — one query, 5 ms | not a table |
| the eval results | the scores | **computed** — re-runnable | a table only if you want the history |
| the read cursor | where the collector stopped | **the collector's own state** | control plane, not the archive |

### 2.1 `agent_event` — the big one

Designed in AGENT-INDEX.md §2. Measured on this machine: **658,796 rows,
119.3 MB of Parquet (17.3x of 2.05 GB of raw JSONL)**, queries 1–15 ms.

It holds four producers' rows side by side:

| producer | build | rows |
|---|---|---|
| `claude_code` | 2.1.138 | 658,474 |
| `codex` | 0.180.0 | 149 |
| `opencode` | 1.19.6 | 100 |
| `pi` | 0.73.1 | 73 |

**Claude Code copies the parent's lines into every sub-agent's file.** On
this machine one message was copied **eight** times, and the naive
collector counted its tokens eight times: **716 million input tokens and
155 million output tokens were counted twice**. The collector now skips a
line whose `(session, uuid)` it has already read, so **a message is one
row**. The interesting part is what that did to the two axes:

| | before | after |
|---|---|---|
| rows | 911,792 | 658,796 |
| bytes | 121.4 MB | 119.3 MB |
| the cost of the corpus | $5,349 | **$3,288** |

**The bytes barely moved (-1.7%) while the cost fell 39%.** The copies
were the same text repeated, and zstd compresses repetition almost for
free — so the duplication was nearly free in bytes and expensive in
arithmetic. **Compression and correctness are different axes**, and a
number can be wrong without looking wrong on disk.

**The artifacts live here too**, as rows of `kind = 'artifact'` — the
agent's task list, its todos, its plan, the prompt history. They are
metadata with a payload, which is exactly what a `meta` row already is, so
they cost no new table and no new grain.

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

**This is the one table that copies the user's own data** — the file
contents are the user's code. It is here because the source is pruned
after a month and this is the survivor, but it is a copy, and it should
be a switch: the ledger is complete without it (the *changes* are already
in the tool calls), and the copy is what makes "what did this file look
like at that moment" answerable.

**No platform in this category does it.** Langfuse, Phoenix, Opik,
LangSmith, Datadog, Grafana and Honeycomb all track agent runs and none
of them tracks the files the agent touched — the closest is a git sha or
a version string on the span. So this table is either our differentiator
or dead weight, and the honest answer is that only the two agents with a
file store of their own (Claude Code's `file-history`, OpenCode's
snapshot repo) make it worth anything; for Codex and Pi the edits are
already in the transcript, and there is nothing extra to collect.

### 2.3 The session facts live on the rows

**There is no session table.** The main table already carries `cwd`,
`git_branch` and `provider`; what is missing is the machine, the user and
the collector that read the transcript — three short strings that are
constant for a session.

**They go on the rows**, the way every observability platform does it
(Datadog puts `env`, `service` and `tags` on every span). Measured on
this machine's 658,796 rows:

| the column | its bytes |
|---|---|
| `repo_path` | 231,717 |
| `git_branch` | 96,719 |
| `endpoint` | 90 |
| `host` | 76 |
| `os_user` | 60 |
| **all five** | **329,953 (0.33 MB)** |

**A dictionary of a few values compresses to almost nothing**, so the
facts are 0.33 MB a quarter rather than a table with a join in front of
every question.

### 2.3 `model_price` — the prices, with their provenance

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

**The lookup is `(provider, model)`, and the provider is not in the
transcript.** LiteLLM's table (7,940 model keys, 6.8 MB, updated daily)
keys the canonical prices as `minimax/MiniMax-M3`,
`minimax/MiniMax-M3.1-Flash`, `zai/glm-5` — so the model name is only half
the key. The other half comes from **which endpoint served the session**,
and no transcript records that. So the collector takes the provider from
the configuration it ingested through, and the session row carries it.

**The same model name has up to nineteen different prices**, because every
gateway that resells it sets its own: `MiniMax-M3` appears 39 times in
that table, in 19 distinct prices (3e-7 × 11 entries, 1.5e-7 × 7, and
seventeen more). A price table keyed on the model alone is not a price
table, it is a guess.

**The missing-price state is a first-class outcome.** `MiniMax-M4` has no
canonical entry at all — the newest model this machine used is priced
only through a reseller. So the lookup is: exact `(provider, model)` →
the model's canonical provider entry → alias → fuzzy → **unpriced**, and
the last one is a *flagged* result, never a silent zero. A dashboard that
shows "$0" for 97.8% of your tokens is worse than one that says "no
price".

### 2.4 `agent_eval` — the rubrics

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
```

**The results are not a table by default.** A score is a query over
`agent_event` with a rubric attached, so it can be re-run; a table of
results is worth having when you want to compare *the score as it was
given* with *the score as it is computed now* — which is a history of
judgements, and is a real thing to want.

### 2.5 What is not a table

- **A manifest of transcripts.** Every line becomes a row; there is nothing
  to account for, and the manifest would be as big as the table it audits.
- **The tokens.** They are on the message rows; a separate usage table
  would count them twice.
- **The cost rollup.** It is one `GROUP BY` over the message rows — five
  milliseconds on this machine's corpus. It becomes a table only if the
  dashboard gets slow.
- **The file contents inside the event rows.** The content is in
  `agent_file_version`; the event row points at it by path and version.
- **The read cursor.** That is the collector's bookkeeping, so it lives in
  the control plane (the instance's own SQLite), not in the archive.

### 2.6 How volatile is all this?

| | the schema | the rows |
|---|---|---|
| `agent_event` | append-only columns; a new question gets a new column, never a changed one | append-only; 658,796 rows today |
| `agent_file_version` | the same rule | append-only; the source is pruned, so this is the survivor |
| `model_price` | stable | **the volatile one** — the upstream table changes daily, so rows are versioned by date and never overwritten |
| `agent_eval` | stable | changes when you edit a rubric — which is the point |

**So the schemas are stable and the data is append-only.** The one thing
that genuinely moves is the price table, and it moves by *adding rows*,
which is what makes an old cost reproducible.

### 2.7 What is this for, if not enterprise compliance?

**This is the operator's ledger.** The transcripts never leave the machine
— they hold unredacted prompts, thinking, and code — and that is the point:
the owner's own work stays local. What an enterprise audit actually reads
is the **git side** (the code, the commits, the pull requests), and that is
already versioned and signed by someone else's tool.

What this store adds on top of git is the part git does not have: **what
the agent did between the commits** — the commands it ran, the files it
read, the ones it edited, the tokens it burned, and the ideas it had on
the way.

**And there is no tamper-evidence machinery here.** Hash chains, signed
manifests, per-row hashes — none of it. The requirement is "know what
happened and what it cost", and that is answered by the columns. The
audit tools that do build chains (agit, akmon, Ithilien) keep their own
append-only log as the artifact of record, which is a different product
from a local index of someone else's transcripts. If someone later asks
"how do I prove this file was not changed", the honest answer then is
"copy the shard somewhere else, or put it in git" — a decision worth
making when it is asked, not a mechanism to build in advance.

## 3. Ingestion

**One pipeline, four adapters, one writer.**

```
Claude Code JSONL ─┐
Codex rollout JSONL ─┤
Pi session JSONL ───┼──► parse ──► normalise ──► agent_event ──► Parquet (zstd 22)
OpenCode SQLite ────┘      │            │              │
                           │            │              └──► the cost rollup (a query)
                           │            │
                           │            ├──► file versions ──► agent_file_version
                           │            ├──► artifacts ──────► agent_event (kind='artifact')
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

The cursor itself lives in the control plane — the instance's own SQLite —
not in the archive:

```sql
-- in the control plane, not in the ledger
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

The facts go on the session row (§2.3) — one row per session, not per
event: the host, the user, the repository, the branch, the head, when it
was ingested, and which collector version read it.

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
| what did this machine spend this month? | one `GROUP BY` over the message rows × the price table |
| what did the session cost, by model? | `SELECT model, sum(...) FROM agent_event WHERE kind='message' AND session_id=$S GROUP BY 1` × the price table |
| which model is expensive here? | `ORDER BY cost DESC` over the daily rollup |
| what ran, when, and who was it? | the session columns on the rows |
| what did the agent change on disk? | `agent_file_version` where `source='agent'` |
| which sessions had a failure, and where? | `agent_event` where `is_error`, by session |
| which files did a session change? | `agent_file_version` where `source='agent'` and the session's time window |
| which tokens had no price? | `WHERE priced = false` — the number is missing, and that is the report |

### 4.2 The cost of the corpus, measured

The corpus on this machine is 26 days of real usage. Priced against
LiteLLM's table with the best available alias:

| model | the price used | input | output | cache read | total |
|---|---|---|---|---|---|
| `MiniMax-M3` | `minimax/MiniMax-M3` | $236.82 | $137.76 | $2,341.55 | **$2,716.12** |
| `MiniMax-M3.1-Flash` | `minimax/MiniMax-M3.1-Flash` | $44.55 | $24.93 | $199.11 | **$268.59** |
| `glm-5` | `zai/glm-5` | $28.51 | $25.48 | $178.16 | **$232.14** |
| `MiniMax-M4` | *no canonical entry* | $25.00 | $10.39 | $35.53 | **$70.92** |
| `GLM-4.5-Air` | `zai/glm-4.5-air` | $0.04 | $0.02 | $0.00 | **$0.06** |
| | | | | | **$3,287.82** |

**About $3,790 a month at list prices.** Two things that number says:

- **Cache reads are 97.8% of the tokens and 84.9% of the money.** A cost
  view that does not break out the cache tiers is useless.
- **This is a list price, not this machine's price.** The gateway it uses
  has its own, which no public table knows — hence the manual override row.

### 4.3 The audit story

**"Audit" here means traceability, not tamper-evidence.** The question is
"what ran, what did it cost, what did it change, and can I show it" — and
every one of those is a query over the tables:

| the question | where the answer is |
|---|---|
| what ran, when, in which session, on which machine | the rows' own columns |
| what did it cost | the message rows' usage × `model_price` |
| which commands did it run | the `tool_call` rows |
| which files did it change | `agent_file_version` |
| which files did it *say* it changed | the `tool_call` rows' inputs — and the two disagreeing is itself a finding |

**There is no hash chain, no signature and no manifest.** That was my
invention, not a requirement: the requirement is to know what happened,
and columns answer that. The tools that build chains keep their own
append-only log as the artifact of record — a different product from a
local index of someone else's transcripts.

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
| the intent | what the agent meant to do | `agent_event` where `kind='artifact'` |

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
| Parquet instead of JSONL or SQLite | 2.05 GB → **119.3 MB (17.3x)** |
| `COMPRESSION_LEVEL 22` instead of the default 1 | **48% smaller** than level 1 on the same rows |
| `ROW_GROUP_SIZE 4000000` | with the level above |
| `PARQUET_VERSION 'v2'` | with the level above |
| **ordering** | see below — the one that is free |
| **no content-addressing** | measured worse, twice |

### 7.1 Where the compression actually comes from

**Not from splitting the tool arguments into columns.** Measured on the
same rows, the two shapes side by side:

| the shape | rows | bytes |
|---|---|---|
| **the platform shape**: one row per model call, the payload one JSON blob | 340,121 | **100.3 MB** |
| **our shape**: one row per block, the payload split into typed columns | 578,494 | **115.6 MB** |

**So the split costs 15% and buys the predicates**: `WHERE in_file = $PATH`
instead of pulling the value out of JSON, and per-column statistics for
the filters. The 17x itself is **Parquet + zstd 22** — the platforms get
that too, from ClickHouse (`input/output CODEC(ZSTD(3))` in Langfuse) and
from their event stores.

**It is a real choice, not a necessity.** Smaller means the platform
shape; queryable means the split. The three pillars are all questions, so
the split's 15% buys what the product is for.

### 7.2 Ordering beats deduplication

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

### 7.3 What a hash chain would have cost (measured, then dropped)

The idea was a per-row hash chain, so that a later edit to the archive
would be detectable. Measured on this machine, on the same 658,796 rows:

| what is added | size | what it proves |
|---|---|---|
| the event table, as it is | 121.4 MB | — |
| **+ one 32-char hash per row** | 136.0 MB (+14.6 MB) | this row was not edited |
| **+ two hash columns per row** (a chain) | 150.7 MB (+29.2 MB) | this row was not edited, and the order and count are intact |
| **one hash per session** | 20.7 KB (661 sessions) | this run was not edited |
| **one hash per shard** | 64 bytes a shard | this shard was not edited |

**The numbers are why the question was worth measuring — and then the
requirement turned out not to exist, so all of it is dropped.** The
hashes are random and do not compress, so a per-row chain would have cost
a quarter of the store to answer a question nobody asked.

What stays is the cheap part that comes free with the format: **Parquet's
own page checksums catch corruption and truncation**, and the writer's
row counts catch a shard that was never finished.

### 7.4 The tiering

Hot and cold, split by **whether the row has text** — measured on the
transcripts: structure 32.5 MB (62.2x) and text 62.1 MB. The hot tier is
the recent window in DuckDB; the cold tier is sealed Parquet shards.

**The cold writer does not set the compression level yet** — `cold.rs`'s
two COPY statements use `COMPRESSION ZSTD` only, which is level 1. Adding
`COMPRESSION_LEVEL 22`, `ROW_GROUP_SIZE 4000000` and `PARQUET_VERSION 'v2'`
is a three-line change that is worth **48%** on every cold shard. That is
the first thing to fix in the product code.

### 7.5 What we refuse to do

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
| **Audit** | what ran, what it cost, what it changed |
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

## 8b. The archive: the verbatim layer

**The index is a derivation; the archive is the source.** Claude Code
prunes its transcripts (nothing on this machine is older than 60 days), so
the product keeps its own copy of the raw lines — and the two layers do
different jobs:

| | the index | the archive |
|---|---|---|
| what it is | the parsed rows in Parquet | the raw JSONL, verbatim, compressed |
| what it answers | the three pillars, in SQL | "show me the original line" |
| what it costs | 119.3 MB (17.3x) | 287 MB (xz) or 354 MB (zstd) |
| how it is read | a query, 0.08 s | decompress and grep, 12–70 s |

**Two layers is what the platforms do** (read from their sources, §9):
Langfuse keeps the payloads in a blob store beside its ClickHouse tables
(encrypted); LangSmith moves the big payloads to S3 and keeps the pointer;
agentsview has a `docbank` beside its SQLite; Honeycomb has an S3 archive
it can restore from; Claude Code itself keeps `file-history` beside the
transcripts; OpenCode keeps a snapshot repo beside its database. The ones
that do not copy — ccusage, claude-view — are betting the source survives.

**The archive format, measured on this machine's 2.2 GB of transcripts:**

| | size | write | read back |
|---|---|---|---|
| the raw tar | 2.23 GB | — | — |
| **xz -9** | **287.4 MB (7.7x)** | 95 s | **69.7 s** |
| **zstd -19** | 354.4 MB (6.3x) | 77 s | **12.5 s** |

**xz is 19% smaller and 5.6x slower to read.** The archive exists to be
dug into, so the read-back decides it: **zstd -19**.

**The index points into the archive.** A row that says the agent ran
something must be able to lead to the original line — that is what makes
the archive an audit trail rather than a second copy — so the index keeps
`src_path` and `line_no` (about 0.7 MB on 900 thousand rows).

**What this makes the product:** three layers, not two stores — the hot
table, the cold shards, and the verbatim archive — and one rule: **the
index may be wrong; the archive may not.**

## 9. What the existing tools do — the survey

Read from source, not from the READMEs. Full detail in the issue that
accompanies this document; the short form:

| project | what it does | what we take | what we do not |
|---|---|---|---|
| **ccusage** | reads 20 agents' logs, adds up tokens against LiteLLM's table | the price resolver's layers (exact → alias → fuzzy → unpriced), the price schedule, the block window | fetching prices from a moving branch; no price provenance; re-reading everything every run |
| **agit / akmon / Ithilien** | append-only hash-chained, signed session logs | **nothing** — their problem is a log that is the artifact of record; ours is an index of someone else's transcripts. Worth remembering as a shape, not a feature to build |
| **atuin** | shell history, now with agent hooks | **the tool boundary** — record commands as they run, not after | — |
| **claude-usage** | SQLite with a `processed_files` table | the incremental cursor (§3.2) | — |
| **agentsview / claude-view / Wake / omnilogue** | browse and search sessions | the file-history diff; the CJK bigram side-index; the retention warning; "left behind"; strip-images | uncompressed SQLite copies; re-parsing per query |
| **inspect_ai / promptfoo / Ragas / DeepEval** | evaluate trajectories | the score shape, the trajectory metrics, the span-forest model, `gen_ai.evaluation.result` | driving the agent; needing a gold trajectory; scorers as code |
| **Langfuse / Phoenix / Opik / Weave** | hosted trajectory platforms | the score-attaches-to-a-run model | the hosted part |

**What the platforms do with the same questions** (read from their
schemas, not their marketing):

| | Langfuse | Phoenix | Opik | LangSmith | Datadog | Grafana | Honeycomb |
|---|---|---|---|---|---|---|---|
| the record | wide row + JSON payload | wide row + `attributes` JSONB | wide row + JSON | run tree | wide row + `meta.*` | OTel attributes | wide event |
| a session table | no (derived view) | yes (id + span only) | yes (id + span only) | no | no (a key you write) | no | no |
| prices | own table, **overwritten on change** | built-in + custom | own tables, custom has history | **versioned by an activation date** | own rate card, cost frozen on the record | own metric | none |
| the rubric | scores only | `evaluators` as data | automation rules as data | evaluators as objects | experiment | evals | no |
| retention | unlimited by default | unlimited by default | none built in | 14 / 180 days (cloud) | 15 days (cloud) | not confirmed | 60 days |
| files the agent changed | no | no | no | no | no | no | no |

**Three things they all do the same way, and one they all skip.**

1. **The record is a wide row with a JSON payload.** None of them splits
   the tool arguments and the results into typed columns — those live in
   the input/output JSON. **We do**, and that is most of why our file is
   17x smaller than the raw.
2. **The cost is computed at ingest and frozen onto the record.** Only
   LangSmith versions the prices by date; Langfuse overwrites the price
   row, so an old run's cost drifts when a price changes. We keep the
   price row with its date and its source, and **we do not freeze the
   cost** — it is computed from the rows, so it can be recomputed.
3. **The rubric is data, so it can be re-run** (Phoenix's `evaluators`,
   Opik's automation rules, LangSmith's evaluators). Our rubric table is
   the same idea.
4. **Nobody tracks the files the agent changed.** That is the whole of
   our difference in this category — and the one thing the platforms have
   no answer for.

**The four gaps, stated plainly:**

1. No unified event store: the money tools and the audit tools keep
   separate copies.
2. No price provenance: nothing records which price table produced a cost.
3. No "who": no tool records the machine, the user, the repo, the branch.
4. No file-change history: no tool makes "what did the agent change, in
   which version" a first-class thing you can query across agents.

---

## 10. The build order

| step | what it is | why it is here |
|---|---|---|
| 1 | the `agent_event` collector for the four agents | done, in the experiment |
| 2 | the cold writer's compression level (`cold.rs`) | three lines, worth 48% on every shard |
| 3 | the session columns + `model_price` + the cost query + the cost page | the first pillar. The **provider** has to be recorded from the configuration the collector ingested through — without it the price lookup is a guess |
| 4 | `agent_file_version` (the two stores that exist) | the history layer nobody has |
| 5 | the artifact rows (`kind='artifact'`) | intent, for evaluation |
| 6 | `agent_eval` + the SQL scorers | the evaluation pillar, without shipping code |
| 7 | the export to OTel spans | the interop, and the way scores leave |
| 8 | the console pages | the surface, once the data answers |
| 9 | the MCP tools | the agent-facing surface |

**What is deliberately not in this list:** a vector store (the search is
lexical, and a vector index costs more than it earns on a local corpus),
a hosted component (the product is local-first, and the transcripts are
private), and a diff store (§7.4).

---

## 11. The numbers, in one place

| | measured on this machine |
|---|---|
| the corpus | 630 Claude Code transcripts + 5 Pi + 5 OpenCode + 4 Codex rollouts, 2.05 GB of JSONL |
| the event table | **658,796 rows · 119.3 MB of Parquet (17.3x)** |
| the same rows, platform-shaped | 340,121 rows · **100.3 MB** — the split costs 15% and buys the predicates |
| the copies Claude Code makes | one message copied **8×** ⇒ **716M input tokens counted twice** ⇒ deduped ⇒ the cost fell 39% while the bytes fell 1.7% |
| queries | 1–15 ms |
| the file-history table | 20,424 versions · 296.3 MB raw → **7.6 MB (39.1x)** when ordered |
| the cost of the corpus | **$3,287.82** for 26 days at list prices (~$3,790 a month) |
| the price table | 7,940 model keys, 6.8 MB, updated daily — most of our models have no bare-name entry |
| a per-row hash chain would have cost | **+29.2 MB (+24%)** — measured, then dropped: there was no requirement for it |
| the four agents | one table, four producers, one set of questions |
| **a year of this machine's usage** | **1.71 GB** of events (against 28.8 GB of raw JSONL) + 91 MB of file versions + 4.6 MB of session facts |
| the session facts as columns | **0.33 MB** on 658,796 rows — five dictionary-encoded strings |
| what the platforms store | a wide row with a JSON payload, the cost frozen onto the record, the rubric as data — and none of them tracks the files an agent changed |
