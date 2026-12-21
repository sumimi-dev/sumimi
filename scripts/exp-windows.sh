#!/usr/bin/env bash
# **The Windows link experiments** — what does the prebuilt DuckDB do when it
# is linked the way the product links it, and which link shape is the one that
# works?
#
#   scripts/exp-windows.sh
#
# One run answers several questions, because the Windows runners' queue is
# long:
#
#   * **C1** the package linked the way the package says (the registration
#     whole, the library ordinary, `/OPT:NOREF`) — the known-good baseline.
#   * **C2** the same without `/OPT:NOREF` — does `/OPT:REF` still lose the
#     catalog with the package as it is published now?
#   * **C3** the library **whole** (`/WHOLEARCHIVE:duckdb_static.lib`) — is
#     whole-archive on the main library what makes the process die before
#     `main`?
#   * **C4** the library ordinary plus `/INCLUDE:` of the catalog's vtable —
#     the one symbol nothing names by hand.
#   * **R1** the Rust probe, the way the product links it today.
#   * **R2** the Rust probe with the library ordinary and `/OPT:NOREF`.
#   * **R3** the Rust probe with the library ordinary and nothing else.
#   * **R4** the Rust probe with the library ordinary and `/INCLUDE:`.
#
# Everything it finds is written to `out-exp/`, and the files are uploaded as
# the job's artifact.

set -uo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$repo/out-exp"
rm -rf "$out"
mkdir -p "$out"

log() { echo "=== $*"; printf '%s\n' "$*" >> "$out/report.txt"; }

win_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi
}

# ---------------------------------------------------------------- the tools
log "the tools"
for tool in cl.exe link.exe lib.exe dumpbin.exe; do
  log "  $tool: $(command -v "$tool" 2>/dev/null || echo MISSING)"
done

CDB=""
for candidate in \
  "/c/Program Files (x86)/Windows Kits/10/Debuggers/x64/cdb.exe" \
  "/c/Program Files/Windows Kits/10/Debuggers/x64/cdb.exe"; do
  [[ -f "$candidate" ]] && CDB="$candidate"
done
if [[ -z "$CDB" ]]; then
  for candidate in /c/Program\ Files*/Windows\ Kits/10/Debuggers/*/cdb.exe; do
    [[ -f "$candidate" ]] && CDB="$candidate"
  done
fi
log "  cdb: ${CDB:-MISSING}"

# ---------------------------------------------------------------- the package
pkg="$out/pkg"
mkdir -p "$pkg"
version="$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$repo/Cargo.lock" | tr -d '"')"
encoded="$(python3 -c "import sys; e=int(sys.argv[1].split('.')[1]); print(f'{e//10000}.{(e//100)%100}.{e%100}')" "$version")"
log "the DuckDB the lock file wants: $encoded"
url="https://github.com/sumimi-dev/dudb/releases/download/duckdb-$encoded/duckdb-$encoded-x86_64-pc-windows-msvc.tar.xz"
log "taking $url"
curl -fsSL --http1.1 --retry 3 --retry-all-errors -o "$out/pkg.tar.xz" "$url" || {
  log "the package could not be taken"
  exit 1
}
# **Which bytes** — the package is republished with the same name, so the
# answer to any question about it is only as good as the fingerprint.
if command -v sha256sum >/dev/null 2>&1; then
  log "the package: $(sha256sum "$out/pkg.tar.xz" | cut -c1-64)"
fi
# **xz on the runner** — `tar xJf` is the fast path; the others are there for
# when the runner's tar has no xz in it.
if ! tar xJf "$out/pkg.tar.xz" -C "$pkg" 2>> "$out/extract.log"; then
  log "tar could not read the package — trying python"
  python3 - "$out/pkg.tar.xz" "$pkg" <<'PY'
import sys, tarfile
with tarfile.open(sys.argv[1], "r:xz") as t:
    t.extractall(sys.argv[2])
PY
fi
ls -la "$pkg" >> "$out/report.txt" 2>&1
log "the package:"
sed 's/^/  /' <<< "$(ls -la "$pkg")"
log "link.txt:"
sed 's/^/  /' "$pkg/link.txt" >> "$out/report.txt"
cat "$pkg/link.txt"

# ---------------------------------------------------------------- the C probe
work="$out/c"
mkdir -p "$work"
cat > "$work/probe.c" <<'EOF'
#include "duckdb.h"
#include <stdio.h>

static void say(const char *what) { printf("probe: %s\n", what); fflush(stdout); }

int main(int argc, char **argv) {
    duckdb_database db;
    duckdb_connection con;
    duckdb_result result;
    char statement[1024];
    const char *path = argc > 1 ? argv[1] : "probe.parquet";

    say("main entered");

    if (duckdb_open(0, &db)) { say("open FAILED"); return 1; }
    say("opened");
    if (duckdb_connect(db, &con)) { say("connect FAILED"); return 2; }

    /* **No downloading** — what works from here on is what is compiled in. */
    if (duckdb_query(con,
        "SET autoinstall_known_extensions=false; SET autoload_known_extensions=false;",
        &result)) {
        printf("probe: the switches FAILED: %s\n", duckdb_result_error(&result));
        return 3;
    }
    duckdb_destroy_result(&result);
    say("autoinstall and autoload are off");

    snprintf(statement, sizeof statement,
             "COPY (SELECT 42 AS answer) TO '%s' (FORMAT PARQUET)", path);
    if (duckdb_query(con, statement, &result)) {
        printf("probe: the parquet WRITE FAILED: %s\n", duckdb_result_error(&result));
        return 4;
    }
    duckdb_destroy_result(&result);
    say("wrote the parquet file");

    snprintf(statement, sizeof statement,
             "SELECT answer FROM read_parquet('%s')", path);
    if (duckdb_query(con, statement, &result)) {
        printf("probe: the parquet READ FAILED: %s\n", duckdb_result_error(&result));
        return 5;
    }
    if (duckdb_value_int64(&result, 0, 0) != 42) { say("the answer is not 42"); return 6; }
    duckdb_destroy_result(&result);
    say("read back 42");

    say("OK");
    duckdb_disconnect(&con);
    duckdb_close(&db);
    return 0;
}
EOF

# **A run** — the exit code, and, when it died, the debugger's stack.
run_one() {
  local name="$1" exe="$2" map="${3:-}"
  local dir="$out/run-$name"
  mkdir -p "$dir"
  log "--- run $name"
  ls -la "$exe" 2>&1 | sed 's/^/    /' | head -3
  ( cd "$dir" && "$exe" "probe.parquet" ) > "$dir/stdout.txt" 2>&1
  local code=$?
  log "    exit code: $code"
  sed 's/^/    /' "$dir/stdout.txt" >> "$out/report.txt" 2>/dev/null || true
  sed 's/^/    /' "$dir/stdout.txt" | head -40
  # **A crash** — the codes MSVC's runtime uses for the hardware exceptions.
  if [[ "$code" -ne 0 && -n "$CDB" ]]; then
    log "    under the debugger:"
    # **The options come before the image** — `cdb` reads everything after the
    # image as the program's own arguments, so `-c` has to be in front, and
    # the image has to be a Windows path (`cdb` is a native program and does
    # not read the one Git Bash writes).
    ( cd "$dir" && MSYS2_ARG_CONV_EXCL='*' "$CDB" -c "g; .ecxr; k 30; r; q" \
        "$(win_path "$exe")" ) > "$dir/cdb.txt" 2>&1
    sed 's/^/    /' "$dir/cdb.txt" | head -60 >> "$out/report.txt"
    head -50 "$dir/cdb.txt"
    # **The names** — a library without debug information only gives the
    # debugger numbers; the map file says what they are.
    if [[ -n "$map" && -f "$map" ]]; then
      python3 "$repo/scripts/exp-resolve.py" "$map" "$dir/cdb.txt" > "$dir/resolved.txt" 2>&1
      sed 's/^/    /' "$dir/resolved.txt" | head -40 >> "$out/report.txt"
      head -40 "$dir/resolved.txt"
    fi
  fi
}

# **A C link** — the package, the way the configuration says.
link_c() {
  local name="$1" flags="$2" libs="$3"
  local exe="$work/$name.exe"
  local map="$work/$name.map"
  log "=== C link $name"
  log "    flags: $flags"
  log "    libs:  $libs"
  # shellcheck disable=SC2086
  ( cd "$work" && MSYS2_ARG_CONV_EXCL='*' cl.exe /nologo /MD /DDUCKDB_STATIC_BUILD \
      "/I$(win_path "$pkg")" "$(win_path "$work/probe.c")" "/Fe:$(win_path "$exe")" \
      /link $flags "/MAP:$(win_path "$map")" "/LIBPATH:$(win_path "$pkg")" $libs ) \
    > "$work/$name.link.txt" 2>&1
  local code=$?
  log "    link exit code: $code"
  tail -20 "$work/$name.link.txt" | sed 's/^/    /'
  if [[ $code -ne 0 ]]; then
    log "    the link failed — not run"
    return
  fi
  run_one "c-$name" "$exe" "$map"
}

# The one symbol nothing names by hand: the catalog's vtable. It lives in the
# object that has `DuckCatalog::DuckCatalog` in it.
CATALOG_VTABLE='??_7DuckCatalog@duckdb@@6B@'

link_c "c1-baseline" "/OPT:NOREF" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib duckdb_static.lib rstrtmgr.lib"
link_c "c2-ref" "" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib duckdb_static.lib rstrtmgr.lib"
link_c "c3-wholemain" "/OPT:NOREF" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib /WHOLEARCHIVE:duckdb_static.lib rstrtmgr.lib"
link_c "c4-include" "/INCLUDE:$CATALOG_VTABLE" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib duckdb_static.lib rstrtmgr.lib"
# **The library whole, and no registration at all** — if this one runs, the
# thing that dies is the registration's initializer and not the library's own
# globals; if it dies too, the library's own objects are what whole-archive
# drags in.
link_c "c5-wholemain-noreg" "/OPT:NOREF" \
  "/WHOLEARCHIVE:duckdb_static.lib rstrtmgr.lib"
# **The library whole, and the linker pruning** — is `/OPT:NOREF` needed at all
# when the library goes in whole?
link_c "c6-wholemain-ref" "" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib /WHOLEARCHIVE:duckdb_static.lib rstrtmgr.lib"
# **Folding instead of pruning** — `/OPT:REF` is the default, and with it comes
# `/OPT:ICF` (identical code folding). If folding is what breaks the engine,
# `/OPT:NOICF` is the smaller hammer and costs no size.
link_c "c7-noicf" "/OPT:NOICF" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib duckdb_static.lib rstrtmgr.lib"
link_c "c8-wholemain-noicf" "/OPT:NOICF" \
  "/WHOLEARCHIVE:duckdb_static_extension_autoregister.lib /WHOLEARCHIVE:duckdb_static.lib rstrtmgr.lib"
# **The library twice, with the registration between** — the shape the product
# has: the marker crate links the package's library, and `libduckdb-sys` puts a
# second copy of the same file inside its own rlib.
link_c "c9-double-library" "/OPT:NOREF" \
  "duckdb_static.lib /WHOLEARCHIVE:duckdb_static_extension_autoregister.lib duckdb_static.lib rstrtmgr.lib"
# **The registration after the library, and nothing after it** — the order the
# marker crate emits when the product's rlib is not there to satisfy it.
link_c "c10-registration-last" "/OPT:NOREF" \
  "duckdb_static.lib /WHOLEARCHIVE:duckdb_static_extension_autoregister.lib rstrtmgr.lib"

# ---------------------------------------------------------------- what is in it
log "=== dumpbin: what the registration archive is"
{
  echo "### the registration archive"
  MSYS2_ARG_CONV_EXCL='*' dumpbin.exe /symbols "$(win_path "$pkg/duckdb_static_extension_autoregister.lib")" 2>&1 | head -60
  echo "### the main library's header (the machine, the sections)"
  MSYS2_ARG_CONV_EXCL='*' dumpbin.exe /headers "$(win_path "$pkg/duckdb_static.lib")" 2>&1 | head -40
} > "$out/dumpbin.txt" 2>&1
log "    dumpbin wrote $(wc -l < "$out/dumpbin.txt") lines to out-exp/dumpbin.txt"
head -30 "$out/dumpbin.txt" | sed 's/^/    /'

# ---------------------------------------------------------------- the Rust probe
log "=== the Rust probe"
# **Microsoft's link.exe, not Git Bash's `link`** — the shell has a coreutils
# program of that name and it is first on the PATH.
msvc_dir="$(dirname "$(command -v cl.exe)")"
real_link="$msvc_dir/link.exe"
log "    the linker the wrapper calls: $real_link"
# **The wrapper only records** — it does not add flags. Adding them there broke
# every link (the same `/MAP:` file was asked for by every build script's link,
# and `%*` re-expanded a path with a space in it into two arguments). The flags
# go to cargo as a target-only rustc flag instead, which is also the shape the
# fix would take.
wrap="$out/linkwrap.cmd"
{
  echo '@echo off'
  echo "echo %* >> \"$(win_path "$out/linkargs.txt")\""
  echo "\"$(win_path "$real_link")\" %*"
} > "$wrap"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$(win_path "$wrap")"
: > "$out/linkargs.txt"

build_rust() {
  local name="$1" mode="$2" noref="$3" flags="$4"
  local map="$out/rust-$name.map"
  log "=== Rust build $name (EXP_LINK_MODE=$mode, EXP_NOREF=$noref, rustflags: ${flags:-none})"
  (
    cd "$repo" && EXP_LINK_MODE="$mode" EXP_NOREF="$noref" DUCKDB_LIB_DIR="$pkg" DUCKDB_STATIC=1 \
      CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="${flags:+$flags }-C link-arg=/MAP:$(win_path "$map")" \
      MSYS2_ARG_CONV_EXCL='*' cargo build --release --target x86_64-pc-windows-msvc \
      -p exp-probe --bin exp-probe
  ) > "$out/rust-$name.build.txt" 2>&1
  local code=$?
  log "    build exit code: $code"
  grep -E "EXP_LINK_MODE|warning: |error" "$out/rust-$name.build.txt" | head -20 | sed 's/^/    /'
  if [[ $code -ne 0 ]]; then
    tail -30 "$out/rust-$name.build.txt" | sed 's/^/    /'
    return
  fi
  # **The link line rustc actually handed to link.exe** — the question of
  # whether a dependency's `rustc-link-arg` reaches the final link is answered
  # by this file, not by a guess.
  cp "$out/linkargs.txt" "$out/linkargs-$name.txt" 2>/dev/null || true
  : > "$out/linkargs.txt"
  log "    the last link line (what rustc handed to link.exe):"
  {
    # **Only the last invocation** — the file holds every link of the build,
    # and the build scripts' links are not the question.
    python3 - "$out/linkargs-$name.txt" <<'PY'
import sys
data = open(sys.argv[1], errors="replace").read()
parts = data.split("linkwrap.cmd")
last = parts[-1] if len(parts) > 1 else data
for token in last.split():
    if token.startswith(("/OPT", "/WHOLEARCHIVE", "/INCLUDE", "/MAP", "/OUT")) or "duckdb" in token.lower():
        print("   ", token)
PY
  } | sed 's/^/      /' | tee -a "$out/report.txt"
  run_one "rust-$name" "$repo/target/x86_64-pc-windows-msvc/release/exp-probe.exe" "$map"
}

# **p1** is the shape the product was built with in the last round: the
# library ordinary and `/OPT:NOREF` as a target-only rustc flag.
build_rust "p1-ordinary-noref" "ordinary" "0" "-C link-arg=/OPT:NOREF"
build_rust "p2-ordinary-noicf" "ordinary" "0" "-C link-arg=/OPT:NOICF"
build_rust "p3-whole-noref" "whole" "0" "-C link-arg=/OPT:NOREF"
# **p4** is what the product does today: the library whole and the marker
# crate's own `rustc-link-arg=/OPT:NOREF`, which the link line showed it never
# gets.
build_rust "p4-whole-product" "whole" "1" ""

log "=== the end"
