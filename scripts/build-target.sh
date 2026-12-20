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

# **MSVC must not drop what nothing names** — the prebuilt DuckDB is compiled
# with `/Gy` (every function in a section of its own) ⇒ ⇒ ⇒ and MSVC's linker
# drops a function nothing references (`/OPT:REF`) ⇒ ⇒ ⇒ so the catalog is
# dropped ⇒ ⇒ ⇒ and the transaction manager is left without it ⇒ ⇒ ⇒ and the
# database says "DuckTransactionManager should only be created together with
# a DuckCatalog" ⇒ ⇒ ⇒ (and, before that, the static initializer crashes).
#
# **The target's own flags** — a build script's `rustc-link-arg` does not
# reach the binary that links the library (it is the crate's own link), and
# `RUSTFLAGS` would reach the build scripts too (they are for the host) ⇒ ⇒ ⇒
# so it goes in the flags of the target being built.
if [[ "$target" == *windows-msvc ]]; then
  triple="$(echo "$target" | tr '[:lower:]-' '[:upper:]_')"
  export "CARGO_TARGET_${triple}_RUSTFLAGS=${CARGO_TARGET_${triple}_RUSTFLAGS:-} -C link-arg=/OPT:NOREF"
fi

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
