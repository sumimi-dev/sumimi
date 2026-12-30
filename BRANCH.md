# This branch: the agent index — an experiment, not a release

**Branch**: `feat/agent-index-exp` in `sumimi-dev/sumimi`.
**39 commits ahead of `main`.** `main` has none of it, and nothing here
changes the product's shape, its tables, or its release.

**What this branch is**: a local index of what the AI agents on this
machine did — their transcripts read off disk, normalized into three
tables, made searchable, and put back as a **memory** an agent can ask.

It is an experiment because the shape is still moving: the payload
became one column in December 2026, the session facts and the file
versions became their own tables, and the retrieval layer is due to
change again (Tantivy). **Do not merge it into `main` as it stands.**

## What is on it

| the piece | where | what it is |
|---|---|---|
| **the collector** | `service/examples/agent_index_exp.rs` | reads Claude Code, Codex, OpenCode and Pi transcripts and writes one DuckDB file |
| **the table** | `AGENT-INDEX.md` | the design: the DDL, where every column comes from, the compression measurements |
| **the cookbook** | `docs/agent-index.md` | **65 queries with their answers written down** — what an agent can ask |
| **the product around it** | `AGENT-CONSOLE.md` | the console this index is meant to feed |
| **the memory function** | `scripts/agent-memory.sql` | `agent_search(...)` — a DuckDB macro that persists in the index file |
| **the turn view** | `scripts/agent-turn.sql` | `agent_turn` — one derived row per turn: span, calls, tokens, the files it touched |
| **the CLI** | `scripts/agent-search.sh` | asks the index for what it has seen before |
| **the tests** | `service/tests/agent_index/` · `scripts/agent-index-tests.sh` | the schema drift, the document drift, the queries, the traps |
| **the bench** | `benchmarks/agent-bench-2026-12-30/` | the same tasks on the same models, four agents |

## How to run it

```bash
# build the collector (the engine comes from the prebuilt package)
set -a && . .x-cmd/prepare.env && set +a
cargo build --release -p sumimi-service --example agent_index_exp

# collect: all four producers into one index
./target/release/examples/agent_index_exp all ~/.claude/projects /tmp/agent-align

# ask it
scripts/agent-search.sh --db /tmp/agent-align/agent.duckdb "failed migration"
scripts/agent-search.sh --db /tmp/agent-align/agent.duckdb "cargo test" --scope calls

# the tests
scripts/agent-index-tests.sh
```

**The index is three tables, one function and one view**:

| | |
|---|---|
| `agent_event` | one step in the work — a message, a block of prose, a call, a compaction boundary |
| `agent_session_fact` | one fact about a session — its title, its permission mode |
| `agent_file_version` | one version of a file — the path, the version, the moment |
| `agent_search(...)` | the retrieval function: a scan today, an inverted index tomorrow |
| `agent_turn` | the derived row per turn: what it cost, what it called, which files it touched |

## Where it stands

- **452,241 events · 103.0 MB** of Parquet on this machine (20.8x of the
  raw transcripts), across four producers.
- **Every id in it is the source's own** — no id was invented here.
- **The next thing is Tantivy**, and it changes exactly one thing: the
  body of `agent_search`. The parameters, the returned columns and the
  call sites stay.

## The records

- **mneme#519** — the shape and the size: 122.7 → 102.8 MB, the four
  options that were measured and rejected.
- **mneme#521** — the memory function, the turn view, the comparison
  with `ctxrs/ctx`, and the eight gaps that are still open.
- **mneme#498** — the product framing around the index.
