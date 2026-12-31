#!/usr/bin/env bash
#
# **The agent index's tests** —— the queries in `docs/agent-index.md`,
# pinned to their answers.
#
#     scripts/agent-index-tests.sh
#
# ⇒ ⇒ 它跑三样：
#   ① **schema 漂移**（cargo test）：采集器的 DDL 与测试的 DDL 是不是同一份
#   ② **查询**（dudb validate）：每条查询的答案
#   ③ **陷阱**（dudb validate）：错的写法与对的写法，差多少
#
# ⇒ ⇒ 查询那一半是自足的：一个 fixture，十九行，形状是真的那一半的形状。
# ⇒ ⇒ ⇒ 所以它在任何机器上都能跑，**不需要真语料**。
#
# ⇒ ⇒ **要对着真语料再验一遍**，那是另一件事：
#
#     scripts/agent-index-tests.sh --corpus /tmp/agent-everything/agent.duckdb
#
# ⇒ ⇒ ⇒ 它把同样的查询打在真语料上，只看它们跑不跑得动（不比较答案 ——
# ⇒ ⇒ ⇒ 真语料的答案是会长的，测试要的是形状）。
set -eo pipefail

root="${___X_CMD_WSROOT:-}"
if [ -z "$root" ]; then
    root="$(cd "$(dirname "$0")/.." && pwd)"
fi

slt="$root/service/tests/agent_index"
db="$(mktemp -d)/agent.duckdb"

echo "==> the schema and the collector"
cargo test --manifest-path "$root/Cargo.toml" -p sumimi-service --test agent_index_ddl

echo
echo "==> the schema and the fixture"
# **The tables first** — the function below is installed into them.
dudb --db "$db" validate "$slt/00-schema.slt" "$slt/10-fixture.slt"

echo
echo "==> the memory function"
# **The function is installed into the fixture**, so the queries that call
# it (§J) can run against it too.
dudb --db "$db" sql -- "$(cat "$root/scripts/agent-memory.sql")" >/dev/null
dudb --db "$db" sql -- "$(cat "$root/scripts/agent-turn.sql")" >/dev/null

echo
echo "==> the queries"
dudb --db "$db" validate "$slt/20-actions.slt"

echo
echo "==> the traps"
dudb --db "$db" validate "$slt/30-traps.slt"

if [ "$1" = "--corpus" ]; then
    corpus="$2"
    echo
    echo "==> the same queries, against the real corpus"
    # **The corpus's answers grow; its shapes do not.** So the check here
    # is that every query runs and returns something sane.
    dudb --db "$corpus" sql -- "
        SELECT producer, kind, count(*) AS rows
        FROM agent_event GROUP BY 1, 2 ORDER BY 1, 3 DESC LIMIT 50;"
    dudb --db "$corpus" sql -- "
        SELECT model, sum(usage_input_tokens) AS input, sum(usage_output_tokens) AS output
        FROM agent_event WHERE kind = 'message' GROUP BY 1 ORDER BY 2 DESC LIMIT 10;"
    dudb --db "$corpus" sql -- "
        SELECT tool_name, count(*) AS calls,
               count(*) FILTER (WHERE status = 'failed') AS failed,
               count(*) FILTER (WHERE status = 'blocked_by_user') AS refused
        FROM agent_event WHERE kind = 'tool_call' GROUP BY 1 ORDER BY 3 DESC LIMIT 10;"
    dudb --db "$corpus" sql -- "
        SELECT c.tool_name, COALESCE(c.ts, m.ts) AS called_at
        FROM agent_event c
        LEFT JOIN agent_event m
               ON m.producer = c.producer AND m.session_id = c.session_id
              AND m.src_id = c.src_id AND m.kind = 'message'
        WHERE c.kind = 'tool_call' ORDER BY called_at DESC LIMIT 5;"

    # **The row's identity.** The document says a row is named by
    # `(producer, src_id, kind, ord)` -- and that this holds for the rows
    # that have a source id. So it is checked here, against the corpus:
    # a collision is a row that two rows would claim.
    echo
    echo "==> the row's identity"
    dudb --db "$corpus" sql -- "
        SELECT producer,
               count(*) AS rows,
               count(*) FILTER (WHERE src_id = '') AS without_an_id,
               count(DISTINCT (producer, src_id, kind, ord)) AS distinct_keys
        FROM agent_event GROUP BY 1 ORDER BY 2 DESC;"
    collisions="$(dudb --db "$corpus" sql --format csv -- "
        SELECT count(*) FROM (
          SELECT producer, src_id, kind, ord FROM agent_event
          WHERE src_id <> '' GROUP BY 1, 2, 3, 4 HAVING count(*) > 1);" \
        | sed -n '2p' | tr -d '[:space:]')"
    if [ "$collisions" != "0" ]; then
        echo "FAIL: $collisions rows with a source id still collide on (producer, src_id, kind, ord)"
        exit 1
    fi
    echo "  the rows that have a source id do not collide"
fi

echo
echo "==> ok"
