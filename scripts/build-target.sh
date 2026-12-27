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

# **The artefact's path, written down** — three steps of the release ask for
# it: the size, the paths of the build machine, and the engine that is
# inside ⇒ ⇒ ⇒ and **the extension is part of the file's name on Windows**
# (`sumimi.exe`) ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒ three steps spelled it out and all three
# forgot the extension** ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒ the build writes it down, and the
# steps read it** ⇒⇒⇒ ⇒⇒⇒ **⇒ that is the same lesson as the staged
# package's directory: do not guess a name, ask the build** ⇒⇒⇒.
mkdir -p "$repo/target"
artefact="target/$target/release/sumimi"
if [[ "$target" == *windows* ]]; then
  artefact="$artefact.exe"
fi
printf '%s\n' "$artefact" > "$repo/target/artefact-path.txt"

# **The prebuilt, if there is one.** The tool that takes a package fails when
# there is no package for this DuckDB version and this target — and then the
# library is compiled here, which is what always happened before.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
prebuilt=""
if duckdbx fetch --target "$target" > "$log" 2>&1; then
  prebuilt="$(tail -1 "$log")"
  cat "$log" >&2
else
  cat "$log" >&2
  # **A release does not fall back** — `SUMIMI_REQUIRE_PREBUILT=1` says the
  # prebuilt is not optional ⇒ ⇒ ⇒ and a build that quietly compiles its own
  # DuckDB is not the build that was meant ⇒ ⇒ ⇒ so it stops there ⇒ ⇒ ⇒.
  if [[ "${SUMIMI_REQUIRE_PREBUILT:-0}" == "1" ]]; then
    echo "the prebuilt DuckDB is required for $target, and it is not there" >&2
    exit 1
  fi
  echo "compiling DuckDB here instead" >&2
fi

features=""
if [[ -n "$prebuilt" ]]; then
  features="--no-default-features --features duckdb-prebuilt,tls"
  # **Where the package is, written down** — the tool that takes a package
  # stages it wherever it likes, and a job that has to find it again by
  # guessing a directory name is a job that breaks when that name changes.
  # (It did: the name was `duckdb-prebuilt-*` and the tool says `duckdbx/`.)
  mkdir -p "$repo/target"
  printf '%s\n' "$prebuilt" > "$repo/target/prebuilt-dir.txt"
fi

# **The build machine's paths are not in the binary** — the panic locations
# carry the source path, and that path is the build machine's home
# directory (the cargo registry, the checkout). `-C remap-path-prefix` says
# where they go instead.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry=/cargo --remap-path-prefix=$repo=/src"

cd "$repo"

# **The macOS targets are cross-built** — with zig, on a Linux machine. On a
# Mac they are built the ordinary way: the machine is the target.
# **The cross-build script** — it lives in layer 0 ⇒ ⇒ ⇒ the repository that
# owns the engine ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒ ⇒ ⇒ and where it is depends on where the
# checkout is** ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒ ⇒ ⇒ so it is said** ⇒⇒⇒ ⇒⇒⇒ **⇒ ⇒ ⇒ the
# default is the CI's layout (the repository is checked out beside this
# one)** ⇒⇒⇒.
DUCKDBX_SCRIPTS="${DUCKDBX_SCRIPTS:-$repo/duckdbx/scripts}"

case "$target" in
  aarch64-apple-darwin | x86_64-apple-darwin)
    if [[ "$(uname -s)" != "Darwin" ]]; then
      if [[ -n "$prebuilt" ]]; then
        exec env DUCKDB_LIB_DIR="$prebuilt" DUCKDB_STATIC=1 \
          "$DUCKDBX_SCRIPTS/macos-cross-build.sh" "$target" "$repo" -p sumimi --bin sumimi $features
      fi
      exec "$DUCKDBX_SCRIPTS/macos-cross-build.sh" "$target" "$repo" -p sumimi --bin sumimi
    fi
    ;;
esac

if [[ -n "$prebuilt" ]]; then
  exec env DUCKDB_LIB_DIR="$prebuilt" DUCKDB_STATIC=1 \
    cargo build --release --target "$target" -p sumimi --bin sumimi $features
fi
exec cargo build --release --target "$target" -p sumimi --bin sumimi
