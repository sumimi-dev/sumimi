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
# **The manifest** — the release says what it holds: every target, the hash
# of its bytes, and what the checklist said about it. A package that does not
# match the manifest is not the one that was published, and it is not taken.
#
# **When there is no package** (the version moved and `dudb` has not published
# it yet, or the network is not there) the script says so and fails ⇒ ⇒ the
# caller compiles DuckDB itself ⇒ ⇒ ⇒ — unless the caller says the prebuilt
# is not optional (`SUMIMI_REQUIRE_PREBUILT=1`), which is what a release
# does: a release that quietly links its own DuckDB is not the release that
# was meant.
set -euo pipefail

target="${1:?usage: fetch-prebuilt.sh <target> [dir]}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# **A directory the caller names** is used as it is; without one the
# directory carries the package's fingerprint (see `take`).
dir="${2:-}"

encoded="$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$repo/Cargo.lock" | tr -d '"')"
if [[ -z "$encoded" ]]; then
  echo "the lock file does not say which libduckdb-sys this is" >&2
  exit 1
fi
version="$(python3 - "$encoded" <<'PY'
import sys
encoded = int(sys.argv[1].split('.')[1])
print(f"{encoded // 10000}.{(encoded % 10000) // 100}.{encoded % 100}")
PY
)"

release="https://github.com/sumimi-dev/dudb/releases/download/duckdb-$version"

# **The hash of a file.**
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -c1-64
  else
    shasum -a 256 "$1" | cut -c1-64
  fi
}

# **The manifest** — what the release says it holds.
manifest="$repo/target/duckdb-$version-manifest.json"
if ! curl -fsSL --http1.1 --retry 3 --retry-all-errors --retry-delay 3 --connect-timeout 30 --max-time 300 \
    -o "$manifest" "$release/duckdb-$version-manifest.json"; then
  rm -f "$manifest"
  manifest=""
fi

# **What the manifest says about this target** — the hash of its bytes, and
# what the checklist said about it.
manifest_sha=""
manifest_checklist=""
if [[ -n "$manifest" ]]; then
  read -r manifest_sha manifest_checklist <<< "$(python3 - "$manifest" "$target" <<'PY'
import json, sys
try:
    with open(sys.argv[1]) as fh:
        data = json.load(fh)
except Exception:
    print("")
    raise SystemExit(0)
entry = data.get("targets", {}).get(sys.argv[2])
if not entry:
    print("")
    raise SystemExit(0)
check = entry.get("checklist", {})
print(f"{entry.get('sha256', '')} {check.get('done', '?')}/{check.get('of', '?')}")
PY
)"
fi

# **Take one package** — the file it is at, and whether it is the one the
# manifest names.
take() {
  local url="$1"
  local package="$2"

  mkdir -p "$(dirname "$package")"
  if ! curl -fsSL --http1.1 --retry 3 --retry-all-errors --retry-delay 3 --connect-timeout 30 --max-time 900 \
    -o "$package" "$url"; then
    rm -f "$package"
    return 1
  fi

  # **The hash the manifest says** — a file that does not match it is not
  # that file, whatever it says inside.
  if [[ -n "$manifest_sha" ]]; then
    local actual
    actual="$(sha256_of "$package")"
    if [[ "$actual" != "$manifest_sha" ]]; then
      rm -f "$package"
      echo "the package does not match the manifest — it is not the one that was published" >&2
      return 1
    fi
    echo "the package matches the manifest"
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
    stamp="$(sha256_of "$package" | cut -c1-12)"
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

package="$repo/target/duckdb-$version-$target.tar.xz"
if take "$release/duckdb-$version-$target.tar.xz" "$package"; then
  if [[ -n "$manifest_checklist" && "$manifest_checklist" != "6/6" ]]; then
    echo "the checklist of this package was $manifest_checklist — the rest was done on the machine of the target"
  fi
  # **An absolute path** — the build script runs in the crate's directory,
  # so a relative one would point somewhere else.
  echo "the prebuilt DuckDB $version for $target is in $dir"
  (cd "$dir" && pwd)
  exit 0
fi

echo "there is no prebuilt DuckDB $version for $target yet" >&2
echo "  (it would be at $release/duckdb-$version-$target.tar.xz)" >&2
exit 1
