#!/usr/bin/env bash
# **The product binary, on Windows, with the prebuilt DuckDB** — the
# acceptance test: does `sumimi.exe` start, does its DuckDB answer, and is the
# Parquet extension inside the library rather than downloaded?
#
#   EXP_LINK_MODE=whole|ordinary  EXP_NOREF=1|0  scripts/exp-product.sh
#
# **The download is made impossible** — an empty extension directory and a
# proxy that answers nothing. Whatever works from here on is compiled in.

set -uo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$repo/out-product"
rm -rf "$out"
mkdir -p "$out"
report="$out/report.txt"

log() { echo "=== $*"; printf '%s\n' "$*" >> "$report"; }

win_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi
}

# ---------------------------------------------------------------- the package
pkg="$out/pkg"
mkdir -p "$pkg"
version="$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$repo/Cargo.lock" | tr -d '"')"
encoded="$(python3 -c "import sys; e=int(sys.argv[1].split('.')[1]); print(f'{e//10000}.{(e//100)%100}.{e%100}')" "$version")"
url="https://github.com/sumimi-dev/dudb/releases/download/duckdb-$encoded/duckdb-$encoded-x86_64-pc-windows-msvc.tar.xz"
log "taking $url"
curl -fsSL --http1.1 --retry 3 --retry-all-errors -o "$out/pkg.tar.xz" "$url" || {
  log "the package could not be taken"
  exit 1
}
if ! tar xJf "$out/pkg.tar.xz" -C "$pkg" 2>> "$out/extract.log"; then
  python3 - "$out/pkg.tar.xz" "$pkg" <<'PY'
import sys, tarfile
with tarfile.open(sys.argv[1], "r:xz") as t:
    t.extractall(sys.argv[2])
PY
fi
log "the package: $(sha256sum "$out/pkg.tar.xz" | cut -c1-64)"

# ---------------------------------------------------------------- the build
# **The link line is recorded** — Microsoft's `link.exe`, not the shell's
# `link` of the same name.
msvc_dir="$(dirname "$(command -v cl.exe)")"
wrap="$out/linkwrap.cmd"
{
  echo '@echo off'
  echo "echo %* >> \"$(win_path "$out/linkargs.txt")\""
  echo "\"$(win_path "$msvc_dir/link.exe")\" %*"
} > "$wrap"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$(win_path "$wrap")"
: > "$out/linkargs.txt"

mode="${EXP_LINK_MODE:-ordinary}"
noref="${EXP_NOREF:-1}"
# **The flag the final link needs** — a dependency's `cargo:rustc-link-arg`
# does not reach the binary's link (measured: the product's link line had
# `/OPT:REF` 53 times and `/OPT:NOREF` not once), so the flag is handed to
# cargo as a target-only rustc flag instead.
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="${PRODUCT_RUSTFLAGS:--C link-arg=/OPT:NOREF} -C link-arg=/MAP:$(win_path "$out/product.map")"
log "the build (EXP_LINK_MODE=$mode, EXP_NOREF=$noref, RUSTFLAGS=$CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS)"
(
  cd "$repo" && EXP_LINK_MODE="$mode" EXP_NOREF="$noref" \
    DUCKDB_LIB_DIR="$pkg" DUCKDB_STATIC=1 MSYS2_ARG_CONV_EXCL='*' \
    cargo build --release --target x86_64-pc-windows-msvc \
    -p sumimi --bin sumimi --no-default-features --features duckdb-prebuilt,tls
) > "$out/build.txt" 2>&1
code=$?
log "    build exit code: $code"
grep -E "EXP_LINK_MODE|EXP_NOREF|^error" "$out/build.txt" | head -20 | sed 's/^/    /'
if [[ $code -ne 0 ]]; then
  tail -40 "$out/build.txt" | sed 's/^/    /'
  exit 1
fi

log "    what the link line says:"
{
  echo "--- the pruning and folding flags, counted"
  grep -o "/OPT:[A-Z]*" "$out/linkargs.txt" 2>/dev/null | sort | uniq -c
  echo "--- the whole archives"
  grep -o "/WHOLEARCHIVE:[^ ]*" "$out/linkargs.txt" 2>/dev/null | sort | uniq -c
  echo "--- the DuckDB libraries"
  grep -o "[^ ]*duckdb[^ ]*\.lib" "$out/linkargs.txt" 2>/dev/null | sort | uniq -c
} | sed 's/^/      /' | tee -a "$report"

# ---------------------------------------------------------------- it runs
exe="$repo/target/x86_64-pc-windows-msvc/release/sumimi.exe"
log "the binary: $(ls -la "$exe" 2>&1)"

# **No download can succeed** — an empty extension directory and a proxy that
# answers nothing.
export SUMIMI_EXTENSIONS_DIR="$out/ext"
mkdir -p "$out/ext"
export HTTP_PROXY=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9

CDB=""
for candidate in \
  "/c/Program Files (x86)/Windows Kits/10/Debuggers/x64/cdb.exe" \
  "/c/Program Files/Windows Kits/10/Debuggers/x64/cdb.exe"; do
  [[ -f "$candidate" ]] && CDB="$candidate"
done

run() {
  local name="$1"; shift
  local dir="$out/run-$name"
  mkdir -p "$dir"
  log "--- $name: $*"
  ( cd "$dir" && MSYS2_ARG_CONV_EXCL='*' "$exe" "$@" ) > "$dir/stdout.txt" 2>&1
  local code=$?
  log "    exit code: $code"
  sed 's/^/    /' "$dir/stdout.txt" | head -40 | tee -a "$report"
  if [[ $code -ne 0 ]]; then
    log "    it did not finish cleanly"
    # **Where it died** — the options come before the image, and the image is a
    # Windows path (`cdb` is a native program).
    if [[ -n "$CDB" ]]; then
      ( cd "$dir" && MSYS2_ARG_CONV_EXCL='*' "$CDB" -c "g; .ecxr; k 30; r; q" \
          "$(win_path "$exe")" "$@" ) > "$dir/cdb.txt" 2>&1
      sed 's/^/    /' "$dir/cdb.txt" | tail -60 | tee -a "$report"
      if [[ -f "$out/product.map" ]]; then
        python3 "$repo/scripts/exp-resolve.py" "$out/product.map" "$dir/cdb.txt" \
          > "$dir/resolved.txt" 2>&1
        sed 's/^/    /' "$dir/resolved.txt" | head -40 | tee -a "$report"
      fi
    fi
  fi
}

run version --version
run extensions --dir "$out/instance" extension list

# **The product's own Parquet path** — the service crate's example writes a
# Parquet file and reads it back, with the download impossible. It is the
# product's code and the product's link shape, only without the server around
# it.
log "=== the service crate's parquet probe"
(
  cd "$repo" && EXP_LINK_MODE="$mode" EXP_NOREF="$noref" \
    DUCKDB_LIB_DIR="$pkg" DUCKDB_STATIC=1 MSYS2_ARG_CONV_EXCL='*' \
    CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="${PRODUCT_RUSTFLAGS:--C link-arg=/OPT:NOREF} -C link-arg=/MAP:$(win_path "$out/example.map")" \
    cargo build --release --target x86_64-pc-windows-msvc \
    -p sumimi-service --example parquet_probe --no-default-features --features duckdb-prebuilt,tls
) > "$out/build-example.txt" 2>&1
code=$?
log "    build exit code: $code"
if [[ $code -ne 0 ]]; then
  tail -30 "$out/build-example.txt" | sed 's/^/    /'
else
  example="$repo/target/x86_64-pc-windows-msvc/release/examples/parquet_probe.exe"
  mkdir -p "$out/run-example"
  log "--- the example"
  ( cd "$out/run-example" && MSYS2_ARG_CONV_EXCL='*' "$example" ) > "$out/run-example/stdout.txt" 2>&1
  code=$?
  log "    exit code: $code"
  sed 's/^/    /' "$out/run-example/stdout.txt" | head -30 | tee -a "$report"
fi

log "=== the end"
