#!/usr/bin/env bash
# **The prebuilt DuckDB** — take the one `dudb` compiled instead of compiling
# the amalgamation here.
#
#   scripts/fetch-prebuilt.sh <target> [dir]
#
# Compiling DuckDB's amalgamation is 91% to 95% of a build (measured: 11.5 to
# 20.8 minutes per target in the release CI, 2m24s on a 16-core Mac). `dudb`
# compiles it once per target and publishes it; this script fetches it.
#
# The version comes from the lock file — the DuckDB version is encoded in the
# crate's version (1.20001.0 is 2.0.1) — so the package that is fetched is
# the one that matches the engine this build links.
#
# **Two packages for a version** — the one with `httpfs` compiled in, and the
# plain one. The first is the one the product wants: the extension is inside
# the binary, so the package carries no extension file and the product reads
# https without downloading anything. The second is the fallback.
#
# **Which one** — `DUCKDB_PREBUILT_VARIANT=httpfs` asks for the first; the
# default is the plain one, because the httpfs package is newer and its
# numbers are not measured on every platform yet.
#
# **When there is no package** (the version moved and `dudb` has not published
# it yet, or the network is not there) the script says so and fails ⇒ ⇒ the
# caller compiles DuckDB itself ⇒ ⇒ ⇒.
set -euo pipefail

target="${1:?usage: fetch-prebuilt.sh <target> [dir]}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# **A directory the caller names** is used as it is; without one the
# directory carries the package's fingerprint (see `take`).
dir="${2:-}"

variant="${DUCKDB_PREBUILT_VARIANT:-}"

encoded="$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$repo/Cargo.lock" | tr -d '"')"
if [[ -z "$encoded" ]]; then
  echo "the lock file does not say which libduckdb-sys this is" >&2
  exit 1
fi
version="$(python3 - "$encoded" <<'PY'
import sys
encoded = int(sys.argv[1].split('.')[1])
print(f"{encoded // 10000}.{(encoded // 100) % 100}.{encoded % 100}")
PY
)"

# **Take one package** — the file it is at, and whether it has the right
# version. The version is what says the package is the DuckDB this build
# expects: an extension is built for one DuckDB, and the wrong one crashes.
take() {
  local url="$1"
  local package="$2"

  mkdir -p "$(dirname "$package")"
  if ! curl -fsSL --http1.1 --retry 3 --retry-all-errors --retry-delay 3 --connect-timeout 30 --max-time 900 \
    -o "$package" "$url"; then
    rm -f "$package"
    return 1
  fi

  # **The directory carries the package's fingerprint** — the same version can
  # be published again with different bytes (that is what happened to the
  # macOS packages when the archive format was fixed), and the crate that
  # links the library watches the **directory**, not the file inside it ⇒
  # ⇒ ⇒ so with a fixed name it would keep the old library inside its rlib
  # ⇒ ⇒ ⇒ and the product would link the DuckDB of the last build ⇒ ⇒ ⇒.
  local staged="$dir"
  if [[ -z "$staged" ]]; then
    local stamp
    if command -v sha256sum >/dev/null 2>&1; then
      stamp="$(sha256sum "$package" | cut -c1-12)"
    else
      stamp="$(shasum -a 256 "$package" | cut -c1-12)"
    fi
    staged="$repo/target/duckdb-prebuilt-$stamp"
    # **The old ones go** — they are the same library in a previous build,
    # and they take room.
    rm -rf "$repo"/target/duckdb-prebuilt-[0-9a-f]*
  fi

  rm -rf "$staged"
  mkdir -p "$staged"
  tar xJf "$package" -C "$staged"

  local found
  found="$(cat "$staged/version.txt" 2>/dev/null || echo none)"
  if [[ "$found" != "$version" ]]; then
    rm -rf "$staged"
    echo "the prebuilt is DuckDB $found, but this build wants $version" >&2
    return 1
  fi

  dir="$staged"
  return 0
}

# **Windows does not take the prebuilt** — the mechanism is known
# (mneme#433): the library's catalog is registered by a constructor that
# nothing names, and the linker drops it ⇒ ⇒ ⇒ and the whole-archive that
# brings it back also brings the library's own extension registration ⇒ ⇒ ⇒
# so the extensions get registered twice ⇒ ⇒ ⇒ and the static initializer
# crashes ⇒ ⇒ ⇒. The amalgamation is compiled here instead, the way it was
# before the prebuilt existed.
case "$target" in
  *windows-msvc)
    echo "the prebuilt DuckDB is not used on Windows — the amalgamation is compiled here" >&2
    exit 1
    ;;
esac

urls=""
for suffix in "-httpfs" ""; do
  # **Only the one that was asked for** — the plain package by default.
  if [[ "$suffix" == "-httpfs" && "$variant" != "httpfs" ]]; then
    continue
  fi
  if [[ "$suffix" == "" && "$variant" == "httpfs" ]]; then
    continue
  fi
  url="https://github.com/sumimi-dev/dudb/releases/download/duckdb-$version/duckdb-$version-$target$suffix.tar.xz"
  urls="$urls
  $url"
  if take "$url" "$repo/target/duckdb-$version-$target$suffix.tar.xz"; then
    # **An absolute path** — the build script runs in the crate's directory,
    # so a relative one would point somewhere else.
    echo "the prebuilt DuckDB $version for $target is in $dir"
    (cd "$dir" && pwd)
    exit 0
  fi
done

echo "there is no prebuilt DuckDB $version for $target yet" >&2
echo "  (it would be at$urls)" >&2
exit 1
