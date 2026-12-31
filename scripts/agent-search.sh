#!/usr/bin/env bash
#
# **找东西** —— 在索引里找说过某句话的那些行。
#
#     scripts/agent-search.sh --db /tmp/agent-align/agent.duckdb "failed migration"
#     scripts/agent-search.sh --db ... "uptime" --scope calls --limit 5
#     scripts/agent-search.sh --db ... "schema.rs" --file sumimi/src/service/schema.rs
#
# ⇒ ⇒ 它加载 `scripts/agent-memory.sql` 里的那个函数（幂等），
# ⇒ ⇒ 然后把词与过滤器交给它。
#
# ⇒ ⇒ **函数今天直接扫，明天换成 Tantivy** —— 换的是函数体，
# ⇒ ⇒ **这个脚本的形状不动**（参数 · 输出）。

set -euo pipefail

root="${___X_CMD_WSROOT:-}"
if [ -z "$root" ]; then
  root="$(cd "$(dirname "$0")/.." && pwd)"
fi

db=""
query=""
scope="all"
limit="20"
since=""
until=""
producer=""
session=""
file=""
primary_only="false"
as_json="false"

while [ $# -gt 0 ]; do
  case "$1" in
    --db)        db="$2"; shift 2 ;;
    --scope)     scope="$2"; shift 2 ;;
    --limit)     limit="$2"; shift 2 ;;
    --since)     since="$2"; shift 2 ;;
    --until)     until="$2"; shift 2 ;;
    --producer)  producer="$2"; shift 2 ;;
    --session)   session="$2"; shift 2 ;;
    --file)      file="$2"; shift 2 ;;
    --primary-only) primary_only="true"; shift ;;
    --json)      as_json="true"; shift ;;
    --help|-h)   sed -n '3,12p' "$0"; exit 0 ;;
    -*)          echo "unknown option: $1" >&2; exit 2 ;;
    *)           query="$1"; shift ;;
  esac
done

if [ -z "$db" ] || [ -z "$query" ]; then
  echo "usage: agent-search.sh --db <agent.duckdb> <words> [--scope all|transcript|calls|outputs] [--limit n] [--since ts] [--until ts] [--producer p] [--session s] [--file path] [--primary-only] [--json]" >&2
  exit 2
fi

if [ ! -f "$db" ]; then
  echo "no such database: $db" >&2
  exit 1
fi

# **the function and the view** —— 幂等地装进这个库
dudb --db "$db" sql -- "$(cat "$root/scripts/agent-memory.sql")" >/dev/null
dudb --db "$db" sql -- "$(cat "$root/scripts/agent-turn.sql")" >/dev/null

# **the call** —— 参数用 DuckDB 的具名参数（`name := value`）
sql="SELECT * FROM agent_search(
  '$query',
  $limit,
  scope := '$scope',
  since := $([ -n "$since" ] && echo "TIMESTAMP '$since'" || echo "NULL"),
  until := $([ -n "$until" ] && echo "TIMESTAMP '$until'" || echo "NULL"),
  producer_filter := $([ -n "$producer" ] && echo "'$producer'" || echo "NULL"),
  session_filter := $([ -n "$session" ] && echo "'$session'" || echo "NULL"),
  file_filter := $([ -n "$file" ] && echo "'$file'" || echo "NULL"),
  primary_only := $primary_only
);"

if [ "$as_json" = "true" ]; then
  dudb --db "$db" sql --json -- "$sql"
else
  dudb --db "$db" sql -- "$sql"
fi
