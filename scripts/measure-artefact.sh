#!/bin/sh
# Measure one artefact — the three numbers every release records.
#
#   scripts/measure-artefact.sh aarch64-apple-darwin target/aarch64-apple-darwin/release/sumimi
#
# **The three numbers** ⇒ ⇒ — the size (raw and compressed), **the whole run**
# (the process, from the spawn to the exit), and the two probes' results ⇒ ⇒
# ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **a release that is worse than the last one is visible in
# one line** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#
# **The whole run, not the probe's phases** ⇒ ⇒ — the probe times what happens
# *inside* the process ⇒ ⇒ ⇒ ⇒ and the dyld startup (where zig's linker shows
# up: it records the imports of the code it stripped) happens *before* that ⇒ ⇒
# ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#
# **The probes have to be built for the same target** ⇒ ⇒ ⇒ ⇒ — they live
# next to the artefact:
#
#   cargo zigbuild --release --target <target> -p sumimi-service \
#     --example parquet_probe --example ext_probe --example parquet_probe_timed
#
# **It prints a markdown row** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — for
# `ARTEFACTS.md`, the ledger of every release ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
set -eu

TARGET="${1:?usage: measure-artefact.sh <target triple> <binary>}"
BINARY="${2:?usage: measure-artefact.sh <target triple> <binary>}"
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
DIR="$(dirname -- "$BINARY")"
PROBES="${DIR}/examples"
RUNS="${MEASURE_RUNS:-5}"

[ -f "$BINARY" ] || { echo "no such artefact: $BINARY" >&2; exit 1; }

# **An x86_64 artefact on an Apple Silicon machine runs under Rosetta** ⇒ ⇒ ⇒
# ⇒ ⇒ — the probes have to run the same way the artefact would ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
RUNNER=""
if [ "$TARGET" = "x86_64-apple-darwin" ] && [ "$(uname -m)" = "arm64" ]; then
  if arch -x86_64 /usr/bin/true 2>/dev/null; then
    RUNNER="arch -x86_64"
  else
    echo "Rosetta is not installed ⇒ ⇒ the x86_64 probes cannot run" >&2
    exit 1
  fi
fi

RAW=$(wc -c < "$BINARY" | tr -d ' ')
XZ=$(xz -9 -c "$BINARY" | wc -c | tr -d ' ')

# **The whole run** ⇒ ⇒ — the wall time of the probe process, five times, the
# median ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
# (perl for the clock: `date +%s%N` is GNU-only, and macOS's `date` has no
# nanoseconds ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.)
WALL="not measured"
if [ -x "${PROBES}/parquet_probe_timed" ]; then
  WALL=$(
    i=1
    while [ "$i" -le "$RUNS" ]; do
      perl -MTime::HiRes=time -e '
        my $start = time;
        system(@ARGV);
        printf "%.3f\n", time - $start;
      ' $RUNNER "${PROBES}/parquet_probe_timed" 2>/dev/null | tail -1
      i=$((i + 1))
    done | sort -n | awk '{ v[NR] = $1 } END { printf "%.1f ms", v[int((NR + 1) / 2)] * 1000 }'
  )
fi

# **The two probes** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — one is the statement that dies in a
# build whose C++ half is wrong; the other is the `dlopen` path ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
PARQUET="not run"
if [ -x "${PROBES}/parquet_probe" ]; then
  PARQUET=$($RUNNER "${PROBES}/parquet_probe" | awk '/^wrote/ { print $2 " B" }')
fi

EXTENSION="not run"
if [ -x "${PROBES}/ext_probe" ]; then
  if SUMIMI_EXTENSIONS_DIR="${SUMIMI_EXTENSIONS_DIR:-}" $RUNNER "${PROBES}/ext_probe" 2>/dev/null \
      | grep -q "^load: ok"; then
    EXTENSION="ok"
  else
    EXTENSION="FAILED"
  fi
fi

printf '| %s | %s | %s | %s | %s | %s |\n' \
  "$TARGET" "$RAW" "$XZ" "$WALL" "$PARQUET" "$EXTENSION"
