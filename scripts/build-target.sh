#!/usr/bin/env bash
# Build the product for one target.
#
#   scripts/build-target.sh <target>
#
# **The prebuilt DuckDB when there is one for the target** ⇒ ⇒ ⇒ and the
# amalgamation compiled here when there is not ⇒ ⇒ ⇒. The build is the same
# either way — one file to deploy, statically linked DuckDB — only the time
# it takes is different.
set -euo pipefail

target="${1:?usage: build-target.sh <target>}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# **The prebuilt, if there is one.** The fetch script fails when there is no
# package for this DuckDB version and this target — and then the library is
# compiled here, which is what always happened before.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
prebuilt=""
if "$repo/scripts/fetch-prebuilt.sh" "$target" > "$log" 2>&1; then
  prebuilt="$(tail -1 "$log")"
  cat "$log" >&2
else
  cat "$log" >&2
  # **A release does not fall back** — `SUMIMI_REQUIRE_PREBUILT=1` says the
  # prebuilt is not optional ⇒ ⇒ ⇒ and a build that quietly compiles its own
  # DuckDB is not the build that was meant ⇒ ⇒ ⇒ so it stops there ⇒ ⇒ ⇒.
  # Windows is the exception: the prebuilt is not used there at all (the
  # mechanism is in mneme#433) and it compiles its own amalgamation by design.
  if [[ "${SUMIMI_REQUIRE_PREBUILT:-0}" == "1" && "$target" != *windows-msvc ]]; then
    echo "the prebuilt DuckDB is required for $target, and it is not there" >&2
    exit 1
  fi
  echo "compiling DuckDB here instead" >&2
fi

features=""
if [[ -n "$prebuilt" ]]; then
  features="--no-default-features --features duckdb-prebuilt,tls"
fi

# **The build machine's paths are not in the binary** — the panic locations
# carry the source path, and that path is the build machine's home
# directory (the cargo registry, the checkout). `-C remap-path-prefix` says
# where they go instead.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry=/cargo --remap-path-prefix=$repo=/src"

cd "$repo"

# **The macOS targets are cross-built** — with zig, on a Linux machine. On a
# Mac they are built the ordinary way: the machine is the target.
case "$target" in
  aarch64-apple-darwin | x86_64-apple-darwin)
    if [[ "$(uname -s)" != "Darwin" ]]; then
      if [[ -n "$prebuilt" ]]; then
        exec env DUCKDB_LIB_DIR="$prebuilt" DUCKDB_STATIC=1 \
          "$repo/scripts/macos-cross-build.sh" "$target" $features
      fi
      exec "$repo/scripts/macos-cross-build.sh" "$target"
    fi
    ;;
esac

if [[ -n "$prebuilt" ]]; then
  exec env DUCKDB_LIB_DIR="$prebuilt" DUCKDB_STATIC=1 \
    cargo build --release --target "$target" -p sumimi --bin sumimi $features
fi
exec cargo build --release --target "$target" -p sumimi --bin sumimi
