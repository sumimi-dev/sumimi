#!/bin/bash
# **冷层的反复试验** ⇒ ⇒ —— 每一轮送一批数据，然后问一句：送进去的，还在不在 ⇒ ⇒ ⇒.
#
# ⇒ ⇒ **每一轮都是新的实例** ⇒ ⇒（目录是新的）⇒ ⇒ ⇒ —— 免得上一轮的残留把这一轮骗了 ⇒ ⇒ ⇒ ⇒.
# ⇒ ⇒ **每一轮都对两笔账** ⇒ ⇒ ⇒ —— 产品读到的（走 API）与实例里的（热表 + 分片）⇒ ⇒ ⇒ ⇒.
#
# 用法：ROUNDS=3 PORT=3140 bash service/examples/cold_drill.sh
#       CRASH=1 ROUNDS=3 PORT=3140 bash service/examples/cold_drill.sh   # 每轮杀一次服务器
set -u

ROOT=${ROOT:-/Users/l/.x-repo/github.com/sumimi-dev/sumimi}
GOTEST=${GOTEST:-/Users/l/.x-repo/github.com/sumimi-dev/sumimi-gotest@feat~otel-dataset}
DUDB=${DUDB:-$HOME/.local/bin/dudb}
PORT=${PORT:-3110}
ROUNDS=${ROUNDS:-3}
DATASET=${DATASET:-/tmp/otel-cold}
# **The crash** ⇒ ⇒ — kill the server in the middle of the round ⇒ ⇒ (the
# rows that are on the disk must be there when it comes back) ⇒ ⇒ ⇒.
CRASH=${CRASH:-0}
FAILED=0

echo "=== the dataset ==="
ls "$DATASET"/*.pb 2>/dev/null | wc -l | xargs echo "the files:"

# **The instance** ⇒ ⇒ — a new one every round ⇒ ⇒ ⇒ (the old one's files
# must not answer for the new one) ⇒ ⇒ ⇒.
start_instance() {
  local dir=$1
  SUMIMI_APP_URL=/app SUMIMI_JS_DIR=$ROOT/js SUMIMI_ADMIN_PASSWORD=drill-pass \
  SUMIMI_ADMIN_USER=admin SUMIMI_RETENTION_DAYS=90 SUMIMI_COLD_GRACE_DAYS=1 \
  SUMIMI_COLD_INTERVAL_SECS=3 SUMIMI_COLD_MERGE_INTERVAL_SECS=3 \
    "$ROOT/target/release/sumimi" serve --port $PORT --dir "$dir" \
    >> "/tmp/cold-drill.log" 2>&1 &
  PID=$!
  sleep 6
}

for round in $(seq 1 "$ROUNDS"); do
  DIR=/tmp/cold-drill-$round
  rm -rf "$DIR"
  : > /tmp/cold-drill.log
  start_instance "$DIR"

  TOKEN=$(curl -s -X POST "http://127.0.0.1:$PORT/api/login" \
    -H 'content-type: application/json' \
    -d '{"username":"admin","password":"drill-pass"}' |
    python3 -c "import sys,json; print(json.load(sys.stdin).get('token',''))")

  echo "--- the round $round: sending ---"
  (cd "$GOTEST" && go run ./cmd/sumimi-gotest otel send --dir "$DATASET" \
    --url "http://127.0.0.1:$PORT" --user admin --password drill-pass \
    --signal all --encoding protobuf --concurrency 4 2>&1 | tee /tmp/cold-drill-sent.txt | tail -3)

  # **让它安静一会儿** ⇒ ⇒ —— 让封存的钟敲几次 ⇒ ⇒ ⇒（剧本把间隔设成了 3 秒）⇒ ⇒ ⇒.
  sleep 12

  # ⇒ ⇒ **The crash** ⇒ ⇒ — the server is killed where it stands ⇒ ⇒ (the
  # rows that are on the disk have to be there when it comes back) ⇒ ⇒ ⇒.
  if [ "$CRASH" = "1" ]; then
    echo "--- the round $round: the crash ---"
    kill -9 $PID 2>/dev/null
    wait $PID 2>/dev/null
    sleep 2
    start_instance "$DIR"
    TOKEN=$(curl -s -X POST "http://127.0.0.1:$PORT/api/login" \
      -H 'content-type: application/json' \
      -d '{"username":"admin","password":"drill-pass"}' |
      python3 -c "import sys,json; print(json.load(sys.stdin).get('token',''))")
  fi

  sleep 45

  echo "--- the round $round: the tree ---"
  find "$DIR/orgs" -path "*cold*" -name "*.parquet" 2>/dev/null | wc -l | xargs echo "the shards:"
  find "$DIR/orgs" -path "*cold*" -name "*.parquet" -exec ls -l {} \; 2>/dev/null |
    awk '{s+=$5} END {print "the shard bytes:", s+0}'

  echo "--- the round $round: the reads ---"
  # **产品读到的那一份** ⇒ ⇒ —— 走它自己的 API ⇒ ⇒（热表与分片是一张表）⇒ ⇒ ⇒.
  READ=$(curl -s -H "Authorization: Bearer $TOKEN" \
    "http://127.0.0.1:$PORT/api/otel/overview?startAt=0&endAt=1800000000000&bucket=60000" |
    python3 -c "import sys,json; print(json.load(sys.stdin)['totals']['logs'])")
  echo "  the logs the product reads: $READ"

  # **实例里的那一份** ⇒ ⇒ —— 热表 + 分片 ⇒ ⇒ ⇒.
  ORG=$(ls -d "$DIR"/orgs/*/data 2>/dev/null | head -1)
  cp "$ORG/org.duckdb" /tmp/drill-$round.duckdb 2>/dev/null
  cp "$ORG/org.duckdb.wal" /tmp/drill-$round.duckdb.wal 2>/dev/null
  python3 - "$round" "$ORG" "$DUDB" > /tmp/drill-account-$round.txt <<'PY'
import glob, subprocess, sys
round_, org, dudb = sys.argv[1], sys.argv[2], sys.argv[3]
db = f"/tmp/drill-{round_}.duckdb"

def sql(query):
    out = subprocess.run([dudb, "--db", db, "sql", query], capture_output=True, text=True)
    for line in out.stdout.splitlines():
        line = line.strip()
        if line.isdigit():
            return int(line)
    return -1

for table in ("otel_log", "otel_metric", "otel_span"):
    hot = sql(f"SELECT count(*) FROM {table}")
    shards = 0
    for f in sorted(glob.glob(f"{org}/cold/v20/otel/v1/part=*/{table}.*.parquet")):
        shards += sql(f"SELECT count(*) FROM read_parquet('{f}')")
    # **The waiting shards** ⇒ ⇒ —— the rows that are written but not yet
    # visible ⇒ ⇒ (the product does not read them) ⇒ ⇒ ⇒.
    waiting = 0
    for f in sorted(glob.glob(f"{org}/cold/v20/otel/v1/part=*/.pending/{table}.*.parquet")):
        waiting += sql(f"SELECT count(*) FROM read_parquet('{f}')")
    print(table, hot, shards, hot + shards, waiting)
PY
  sed 's/^/  /' /tmp/drill-account-$round.txt

  # **对账** ⇒ ⇒ —— 送进去的与读出来的，一一对上 ⇒ ⇒ ⇒.
  if python3 - "$round" "$READ" <<'PY'
import re, sys
round_, read = sys.argv[1], int(sys.argv[2])
sent_text = open("/tmp/cold-drill-sent.txt").read()
m = re.search(r"the records:\s*([\d\s]+) log records,\s*([\d\s]+) metric points,\s*([\d\s]+) spans", sent_text)
if not m:
    print("  the sent counts were not in the output — the round cannot be judged")
    sys.exit(2)
sent = [int(x.replace(" ", "")) for x in m.groups()]
account = {}
ok = True
for line in open(f"/tmp/drill-account-{round_}.txt"):
    parts = line.split()
    if len(parts) == 5:
        account[parts[0]] = int(parts[3])
        if int(parts[4]) > 0:
            print(f"  **the {parts[0]}: {parts[4]} rows are in a shard that was not published**")
            ok = False
if read != sent[0]:
    print(f"  **the logs: sent {sent[0]}, the product reads {read}**")
    ok = False
if account.get("otel_metric", -1) != sent[1]:
    print(f"  **the metric points: sent {sent[1]}, the instance has {account.get('otel_metric')}**")
    ok = False
if account.get("otel_span", -1) != sent[2]:
    print(f"  **the spans: sent {sent[2]}, the instance has {account.get('otel_span')}**")
    ok = False
print("  the round " + round_ + ": " + ("green" if ok else "**red**"))
sys.exit(0 if ok else 1)
PY
  then :; else FAILED=1; fi

  kill $PID 2>/dev/null
  wait $PID 2>/dev/null
  sleep 2
done
echo "=== the drill is done ==="
if [ $FAILED -eq 0 ]; then echo "the rounds are green"; else echo "**some rounds are red**"; fi
exit $FAILED
