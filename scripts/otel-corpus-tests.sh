#!/usr/bin/env bash
# Check the committed OTLP corpus against the facts we measured about the
# producers.
#
#   scripts/otel-corpus-tests.sh              # check the committed golden corpus
#   scripts/otel-corpus-tests.sh --capture DIR   # capture a fresh corpus first
#
# The golden corpus holds the payloads the four agents really sent, one
# scenario per agent, plus a "redacted" run of some of them — the same
# runs with the producers' content switches off. The checks state what is
# in there, what is not, and which switch decides.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="$here/service/tests/otel_corpus"

if [ "${1:-}" = "--capture" ]; then
    out="${2:?--capture needs a directory}"
    python3 "$dir/capture.py" --out "$out" --redact
    python3 "$dir/normalize.py" --corpus "$out" --out "$out/norm"
    python3 "$dir/check.py" --corpus "$out" --normalized "$out/norm"
    exit $?
fi

python3 "$dir/check.py" --corpus "${CORPUS:-/nonexistent}" --normalized "$dir/golden"
