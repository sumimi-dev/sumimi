#!/bin/bash
# **冷层的账** ⇒ ⇒ —— 送进去的每一行，最后在哪儿 ⇒ ⇒ ⇒.
#
# 用法：bash cold_ledger.sh <一个实例的目录>
# 例：  bash cold_ledger.sh /tmp/cold-drill-1
#
# ⇒ ⇒ **三本账** ⇒ ⇒ ⇒ —— 热表 · 分片 · 待发布的分片（.pending）⇒ ⇒ ⇒ ⇒.
# ⇒ ⇒ **对不上就是丢** ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
set -u
DIR=${1:-/tmp/cold-drill-2}
ORG=$(ls -d "$DIR"/orgs/*/data 2>/dev/null | head -1)
echo "=== the org: $ORG ==="

cp "$ORG/org.duckdb" /tmp/ledger.duckdb 2>/dev/null
cp "$ORG/org.duckdb.wal" /tmp/ledger.duckdb.wal 2>/dev/null

for t in otel_log otel_metric otel_span; do
  echo "--- $t ---"
  echo -n "  the hot rows: "
  ~/.local/bin/dudb --db /tmp/ledger.duckdb sql \
    "SELECT date_trunc('day', timestamp) AS d, count(*) FROM $t GROUP BY 1 ORDER BY 1" 2>&1 | sed -n '2,8p'
  for f in "$ORG"/cold/v20/otel/v1/part=*/*$t*.parquet; do
    [ -f "$f" ] || continue
    echo -n "  the shard $(basename "$f" | cut -c1-22): "
    ~/.local/bin/dudb --db /tmp/ledger.duckdb sql \
      "SELECT count(*) FROM read_parquet('$f')" 2>&1 | sed -n 2p
  done
  echo "  the pending: $(ls "$ORG"/cold/v20/otel/v1/part=*/.pending/*$t* 2>/dev/null | wc -l | tr -d ' ')"
done
