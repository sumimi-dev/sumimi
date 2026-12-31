# The agent bench — three agents, the same six tasks

**What this is.** Six small tasks with objective checkers, run against
Claude Code, Codex, Pi and OpenCode on the same model and the same
endpoint, so the trajectories can be compared. It is the raw material for
the evaluation pillar, and it is how the three collectors were verified
against their sources.

**The numbers (2026-12-30, MiniMax-M3 through the local Anthropic-shaped
endpoint):**

| agent | tasks passed | wall clock | input tokens | output tokens | tool calls | failures |
|---|---|---|---|---|---|---|
| **codex** | **6/6** | 140 s | 350,198 | 5,440 | 24 | 1 |
| **pi** | **6/6** | 153 s | **25,329** | 4,140 | 35 | 1 |
| **opencode** | 5/6 | 377 s | 125,541 | 6,326 | **85** | 4 |

**Three readings.** Codex and Pi both pass everything; OpenCode misses one
and makes **three and a half times** Codex's tool calls. **Codex is the
fastest in wall clock and burns fourteen times Pi's input tokens** — the
context it resends each turn is the cost. Pi is the frugal one: a quarter
of Codex's input tokens and two thirds of the time.

**One run failed to write where it was told to.** OpenCode's `write_read`
resolved its path against the bench root rather than the run's own
directory, so the file landed outside the run and the checker found
nothing. The transcript is valid — it records the path the agent wrote to
— and the other five OpenCode tasks passed.

---

## The tasks

Each task is a directory with a starting state (`setup.sh`), the prompt
(`prompt.txt`), and a checker (`check.sh`, exit 0 means pass).

| task | what it asks | what the checker looks at |
|---|---|---|
| `write_read` | write a file with exact bytes, read it back | the file's content |
| `bugfix_test` | run a failing test, fix the code, run it again | the test passes |
| `count_lines` | count the lines of a file, write the number | the number is right |
| `search` | find every `TODO`, write them to a file | both matches are there |
| `refactor` | fix a bug and add a function | the assertions pass |
| `json_sum` | read a json, write the sum of its values | the sum is right |

---

## Running each agent hermetically

**Every agent's storage is redirected into the run's own directory**, so a
run's transcripts are where the run is, and two runs cannot see each
other. This is what makes the comparison fair and the collection a
one-liner.

### Pi

```bash
pi -p "$PROMPT" --provider anthropic --model MiniMax-M3 \
    --session-dir "$WORK/pi"
```

The session directory is the knob. **Pi does not record its own build**,
and its header's `version` is the *session format* version.

### OpenCode

```bash
XDG_DATA_HOME="$WORK/data" XDG_CONFIG_HOME="$WORK/config" \
    opencode run "$PROMPT"
```

**Two things have to be carried in.** The config (`$WORK/config/opencode/opencode.json`)
names the provider, the model, **and the permissions** — a fresh store asks
for permission on the first edit, and with no terminal to ask on, it
refuses. And the api key is `{env:ANTHROPIC_AUTH_TOKEN}`, because a custom
provider does not pick up the built-in one's credentials.

### Codex

```bash
CODEX_HOME="$WORK/codex" CODEX_API_KEY="$ANTHROPIC_AUTH_TOKEN" \
    codex exec --approve-for-me --skip-git-repo-check "$PROMPT"
```

**A different `CODEX_HOME` is a different Codex**: its config and its
login live there, so both are copied in. And **`--sandbox` cannot be
combined with `--approve-for-me`** — the second one already means
"workspace-write, auto-reviewed". Without it, every command that needs
approval fails, and the transcript is nothing but refusals.

---

## The runner

```bash
python3 run.py pi,opencode,codex            # every agent, every task
python3 run.py pi write_read,search         # one agent, some tasks
```

Each run gets a fresh directory, a `git init` (that is where an agent's
project root is), the task's starting state, and its own storage. The
result is one JSON per run: passed, seconds, exit code, and the output
tails.

---

## Collecting the transcripts

The collector takes several roots, comma separated, because a batch keeps
each run's storage in its own directory:

```bash
cargo run --release --example agent_index_exp -p sumimi-service -- \
    pi      "$(ls -d /tmp/bench/runs/pi/*/pi | tr '\n' ',' | sed 's/,$//')"  /tmp/bench/pi
cargo run --release --example agent_index_exp -p sumimi-service -- \
    opencode "$(ls -d /tmp/bench/runs/opencode/*/data/opencode/opencode.db | tr '\n' ',' | sed 's/,$//')" /tmp/bench/oc
cargo run --release --example agent_index_exp -p sumimi-service -- \
    codex   "$(ls -d /tmp/bench/runs/codex/*/codex/sessions | tr '\n' ',' | sed 's/,$//')" /tmp/bench/cx
```

**The out argument is a directory**; the database is `agent.duckdb` inside
it.

---

## The collectors are verified against their sources

**Recomputing the rows independently from the source files and comparing
is how the Codex bug was found.**

| agent | source | the table |
|---|---|---|
| pi | 5 messages, 9 blocks, 4 calls, 2,509 tokens | 17 rows, **2,509** tokens |
| opencode | 12 messages, 45 parts, 12,685 tokens | 58 rows, **12,685** tokens |
| codex | 6 messages, 10 calls, **127,852** tokens | 49 rows, **127,852** tokens |

The row counts are exactly what the files hold: 1 + 2 + 5 + 9 for Pi (the
session header, two metadata entries, five messages, nine blocks), 1 + 12
+ 45 for OpenCode.

**The Codex bug this found**: a model turn that only calls tools has no
assistant message, so there was no row for that turn's usage to sit on,
and **74% of the tokens went nowhere** (127,852 in the file, 33,883 in the
table). The usage belongs to the model turn, not to the message text, so a
turn that only made tool calls now gets a row of its own.
