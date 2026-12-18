#!/usr/bin/env bash
# **The prebuilt DuckDB** — compile it once, then link it.
#
#   scripts/prebuilt-duckdb.sh stage [dir]   # compile DuckDB and stage the artifacts
#   scripts/prebuilt-duckdb.sh env [dir]     # print the environment the build needs
#
# Compiling DuckDB's amalgamation is 91% to 95% of a build (measured: 11.5 to
# 20.8 minutes per target in CI, 2m24s on a 16-core Mac). The staged directory
# holds what the `duckdb-prebuilt` feature links:
#
#   libduckdb_static.a                          the library
#   libduckdb_static_extension_autoregister.a   the registration of the statically
#                                                linked extensions — `core_functions`
#                                                lives in it, and without it the
#                                                engine starts up with no functions
#   duckdb.h                                    the header
#
# The name matters: the linked path of `libduckdb-sys` links `duckdb_static`
# when `DUCKDB_STATIC` is set, so the file has to be `libduckdb_static.a`.

set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cmd="${1:-env}"
dir="${2:-$repo/target/duckdb-prebuilt}"

stage() {
  echo "compiling DuckDB — this is the slow part, and the reason for the prebuilt"
  cargo build --release --manifest-path "$repo/Cargo.toml" -p sumimi-service --lib

  local lib
  lib="$(find "$repo/target/release/build" -path '*libduckdb-sys*/out/libduckdb.a' -print0 \
    | xargs -0 ls -t 2>/dev/null | head -1)"
  if [[ -z "$lib" ]]; then
    echo "the DuckDB library is not there — the build did not make one" >&2
    exit 1
  fi
  local out="$(dirname "$lib")"

  mkdir -p "$dir"

  # **The registration goes inside the library.** The linker pulls a member
  # out of an archive only when something asks for it, and nothing asks for
  # the registration of the statically linked extensions (`core_functions`
  # lives in it) — so it has to be forced in, and forcing it in *after* the
  # library has been processed leaves its own references unresolved. One
  # archive with the whole-archive flag on it has neither problem: the order
  # of the two `-l` flags on the link line stops mattering.
  local work="$dir/.merge"
  rm -rf "$work"
  mkdir -p "$work"
  cp "$lib" "$work/libduckdb_static.a"
  (
    cd "$work"
    ar -x "$out/libduckdb_static_extension_autoregister.a"
    ar -r libduckdb_static.a ./*.o
  )
  mv "$work/libduckdb_static.a" "$dir/libduckdb_static.a"
  rm -rf "$work"

  # The header: the linked path looks for it next to the library.
  local header
  header="$(find "$repo/target/duckdb-sources" -name duckdb.h -print0 2>/dev/null \
    | xargs -0 ls -t 2>/dev/null | head -1 || true)"
  if [[ -n "$header" ]]; then
    cp "$header" "$dir/"
  fi

  # The version the library was compiled from — the crate's version encodes it
  # (1.20001.0 is DuckDB 2.0.1). A product checks it against the extensions
  # it ships: an extension is built for one DuckDB version.
  local encoded
  encoded="$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$repo/Cargo.lock" | tr -d '"')"
  if [[ -n "$encoded" ]]; then
    python3 - "$encoded" > "$dir/version.txt" <<'PY'
import sys
encoded = int(sys.argv[1].split('.')[1])
print(f"{encoded // 10000}.{(encoded // 100) % 100}.{encoded % 100}")
PY
  fi

  echo "staged in $dir:"
  ls -la "$dir" | sed 's/^/  /'
  [[ -f "$dir/version.txt" ]] && echo "  DuckDB $(cat "$dir/version.txt")"
}

environment() {
  if [[ ! -f "$dir/libduckdb_static.a" ]]; then
    echo "there is no prebuilt DuckDB in $dir — run: scripts/prebuilt-duckdb.sh stage" >&2
    exit 1
  fi
  echo "export DUCKDB_LIB_DIR=\"$dir\""
  echo "export DUCKDB_STATIC=1"
}

case "$cmd" in
  stage) stage ;;
  env) environment ;;
  *)
    echo "usage: scripts/prebuilt-duckdb.sh [stage|env] [dir]" >&2
    exit 1
    ;;
esac
