# The OTLP corpus

What the four agents actually send, captured and kept as test data.

## Why

Reading their binaries told us what they *might* send. Running them told
us what they *do* send — and the two disagreed three times before this
corpus existed. Every claim in the checks below comes from a run.

## What is here

- `capture.py` — runs the agents once per scenario with telemetry pointed
  at a local receiver, and saves the payloads plus the transcript each run
  produced. `--redact` repeats every scenario with the producers' content
  switches off.
- `normalize.py` — turns the payloads into one flat row per event
  (log record, span, metric point), keeping the identity fields apart
  from the rest. Payloads that are not JSON stay opaque.
- `check.py` — the assertions.
- `golden/` — the committed corpus: normalized payloads (`*.jsonl.gz`),
  the facts pulled out of each transcript (`*.source.json`), and the
  printable strings of the protobuf payloads (`*.opaque.json`).

## The scenarios

`qa` (no tool), `read_file`, `fail_cmd` (a command that cannot run),
`multi_step` (two files, so several calls in one turn), `big_output` (a
result too big to read), `subagent` (a sub-agent of its own).

## What the checks say

The facts, as measured:

- **Claude Code's default telemetry** carries the user prompt (redacted
  unless `OTEL_LOG_USER_PROMPTS=1`), the usage and the cost of each API
  request, and — for every tool call that ran — a decision and a result
  event with the **sizes** of the input and the output. No trace, no
  system prompt, no tool definitions, none of the model's own words.
- **Claude Code's detailed path** adds the system prompt (text, hash and
  length), the tool definitions, the turn tree
  (`claude_code.interaction` → `claude_code.llm_request`), the model's
  output (`response.model_output`) and the new context (`new_context`,
  which carries the tool results in full). With
  `OTEL_LOG_USER_PROMPTS=0` the `system_prompt` event disappears
  entirely and the content goes with it.
- **Codex** sends the tool calls with their arguments and their output as
  text, in `codex.tool_result`, whatever the log switches say. The user
  prompt is `[REDACTED]` unless `log_user_prompt = true`, but its length
  is always there.
- **OpenCode** sends application logs — no spans, no `gen_ai` attributes,
  none of the agent's work.
- **Pi** sends nothing at all: there is no OTLP reference anywhere in its
  own code.

## Running it

```sh
scripts/otel-corpus-tests.sh                # check the committed corpus
scripts/otel-corpus-tests.sh --capture /tmp/corpus   # capture a fresh one
```

The capture needs the agents installed and a model to talk to; the check
against `golden/` needs neither.
