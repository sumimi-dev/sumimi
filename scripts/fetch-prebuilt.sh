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
# **When there is no package** (the version moved and `dudb` has not published
# it yet, or the network is not there) the script says so and fails ⇒ ⇒ the
# caller compiles DuckDB itself ⇒ ⇒ ⇒.
set -euo pipefail

target="${1:?usage: fetch-prebuilt.sh <target> [dir]}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="${2:-$repo/target/duckdb-prebuilt}"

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

url="https://github.com/sumimi-dev/dudb/releases/download/duckdb-$version/duckdb-$version-$target.tar.xz"
package="$repo/target/duckdb-$version-$target.tar.xz"

mkdir -p "$(dirname "$package")"
if ! curl -fsSL --retry 3 --retry-delay 3 --connect-timeout 30 --max-time 900 \
  -o "$package" "$url"; then
  rm -f "$package"
  echo "there is no prebuilt DuckDB $version for $target yet" >&2
  echo "  (it would be at $url)" >&2
  exit 1
fi

rm -rf "$dir"
mkdir -p "$dir"
tar xJf "$package" -C "$dir"

# **The package has to be the DuckDB this build expects.**
found="$(cat "$dir/version.txt" 2>/dev/null || echo none)"
if [[ "$found" != "$version" ]]; then
  rm -rf "$dir"
  echo "the prebuilt is DuckDB $found, but this build wants $version" >&2
  exit 1
fi

echo "the prebuilt DuckDB $version for $target is in $dir"
echo "$dir"
