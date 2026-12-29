#!/bin/bash
# **冷层的反复试验** ⇒ ⇒ —— 每一轮送一批数据，然后问一句：送进去的，还在不在 ⇒ ⇒ ⇒.
#
# ⇒ ⇒ **每一轮都是新的实例** ⇒ ⇒（目录是新的）⇒ ⇒ ⇒ —— 免得上一轮的残留把这一轮骗了 ⇒ ⇒ ⇒ ⇒.
# ⇒ ⇒ **每一轮都比三样** ⇒ ⇒ ⇒ —— 热表读到的 · 分片里读到的 · 加起来对不对 ⇒ ⇒ ⇒ ⇒.
set -u

ROOT=/Users/l/.x-repo/github.com/sumimi-dev/sumimi@feat~otel
GOTEST=/Users/l/.x-repo/github.com/sumimi-dev/sumimi-gotest@feat~otel-dataset
PORT=${PORT:-3110}
ROUNDS=${ROUNDS:-3}
DATASET=${DATASET:-/tmp/otel-cold}

echo "=== the dataset ==="
ls "$DATASET"/*.pb 2>/dev/null | wc -l | xargs echo "the files:"

for round in $(seq 1 "$ROUNDS"); do
  DIR=/tmp/cold-drill-$round
  rm -rf "$DIR"
  SUMIMI_APP_URL=/app SUMIMI_JS_DIR=$ROOT/js SUMIMI_ADMIN_PASSWORD=drill-pass \
  SUMIMI_ADMIN_USER=admin SUMIMI_RETENTION_DAYS=90 SUMIMI_COLD_GRACE_DAYS=1 \
    "$ROOT/target/release/sumimi" serve --port $PORT --dir "$DIR" \
    > "/tmp/cold-drill-$round.log" 2>&1 &
  PID=$!
  sleep 6

  TOKEN=$(curl -s -X POST "http://127.0.0.1:$PORT/api/login" \
    -H 'content-type: application/json' \
    -d '{"username":"admin","password":"drill-pass"}' |
    python3 -c "import sys,json; print(json.load(sys.stdin).get('token',''))")

  echo "--- the round $round: sending ---"
  (cd "$GOTEST" && go run ./cmd/sumimi-gotest otel send --dir "$DATASET" \
    --url "http://127.0.0.1:$PORT" --user admin --password drill-pass \
    --signal all --encoding protobuf --concurrency 4 2>&1 | tail -3)

  # **让它安静一会儿** ⇒ ⇒ —— 封存的钟每十秒敲一次 ⇒ ⇒ ⇒.
  sleep 45

  echo "--- the round $round: the tree ---"
  find "$DIR/orgs" -path "*cold*" -name "*.parquet" 2>/dev/null | wc -l | xargs echo "the shards:"
  find "$DIR/orgs" -path "*cold*" -name "*.parquet" -exec ls -l {} \; 2>/dev/null |
    awk '{s+=$5} END {print "the shard bytes:", s+0}'

  echo "--- the round $round: the reads ---"
  for window in "0 1800000000000"; do
    set -- $window
    curl -s -H "Authorization: Bearer $TOKEN" \
      "http://127.0.0.1:$PORT/api/otel/overview?startAt=$1&endAt=$2&bucket=60000" |
      python3 -c "import sys,json; d=json.load(sys.stdin); print('  the logs:', d['totals'])"
    for m in http.server.duration http.server.request.duration; do
      curl -s -H "Authorization: Bearer $TOKEN" \
        "http://127.0.0.1:$PORT/api/otel/metrics?name=$m&limit=1" |
        python3 -c "import sys,json; r=json.load(sys.stdin)['metrics']; print('  the metric', '$m', '=', len(r))"
    done
  done

  kill $PID 2>/dev/null
  wait $PID 2>/dev/null
  sleep 2
done
echo "=== the drill is done ==="
