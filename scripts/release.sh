#!/usr/bin/env bash
#
# The release, in one command.
#
#   scripts/release.sh check            # the four checks, before the tag
#   scripts/release.sh prep 0.9.0       # the version, in every file that carries it
#   scripts/release.sh tag 0.9.0        # the tag, in this repository and the private one
#   scripts/release.sh verify 0.9.0     # the release page, the assets and the image
#
# The whole procedure is in RELEASE.md. This script runs the mechanical parts of it —
# the parts that are easy to get wrong by hand.
#
set -euo pipefail

VERSION_PATTERN='^[0-9]+\.[0-9]+\.[0-9]+$'
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PRIVATE_REPO="${PRIVATE_REPO:-${REPO_ROOT}/../sumimi-pro}"

note() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\n\033[31m%s\033[0m\n' "$*" >&2; exit 1; }

version_of() {
  awk -F'"' '/^version = /{print $2; exit}' "$REPO_ROOT/Cargo.toml"
}

# **The engine's version** — the crate's version encodes it (1.20001.0 is
# DuckDB 2.0.1), and the extension is fetched for the engine's own version.
DUCKDB_VERSION=$(
  CRATE=$(awk '/^name = "libduckdb-sys"/{getline; print $3}' "$REPO_ROOT/Cargo.lock" | tr -d '"')
  CODE=${CRATE#1.}
  CODE=${CODE%%.*}
  echo "$((10#${CODE:0:1})).$((10#${CODE:1:2})).$((10#${CODE:3:2}))"
)

# ---------------------------------------------------------------- check
check() {
  note "the lock file is in sync"
  ( cd "$REPO_ROOT" && cargo metadata --locked --format-version 1 >/dev/null ) \
    || die "the lock file does not match the workspace — the container build would fail (this is what broke v0.8.0)"

  note "the tests"
  ( cd "$REPO_ROOT" && cargo test --workspace )

  note "clippy"
  ( cd "$REPO_ROOT" && cargo clippy --workspace --all-targets -- -D warnings )

  note "the version"
  version_of | grep -Eq "$VERSION_PATTERN" || die "the workspace version is not x.y.z"
  printf 'the workspace version is %s\n' "$(version_of)"

  note "the notes"
  local tag="v$(version_of)"
  [ -f "$REPO_ROOT/.github/release-notes/$tag.md" ] \
    || die "the notes are missing: .github/release-notes/$tag.md"
  printf 'the notes are there: %s\n' ".github/release-notes/$tag.md"
}

# ----------------------------------------------------------------- prep
prep() {
  local version="${1:?the version, x.y.z}"
  echo "$version" | grep -Eq "$VERSION_PATTERN" || die "the version is not x.y.z"

  note "the version in the workspace"
  # The workspace manifest, the dependency requirements of the members, and the
  # lock file's entries for them — one number, everywhere.
  #
  # **Only the workspace's own members.** A blanket `version = "0.x.y"` rewrite
  # also hits the third-party dependencies that happen to carry a 0.x version
  # (`object_store` is 0.12.5) — and a clobbered dependency is a lock file that
  # no longer matches the workspace, which is the trap that cost us v0.8.0.
  python3 - "$REPO_ROOT" "$version" <<'PY'
import re, sys
root, version = sys.argv[1], sys.argv[2]
members = ("sumimi", "sumimi-pro")

# The workspace's own version: the one in `[workspace.package]`.
path = f"{root}/Cargo.toml"
text = open(path, encoding="utf-8").read()
new = re.sub(r'(?m)^version = "0\.\d+\.\d+"', f'version = "{version}"', text, count=1)
if new != text:
    open(path, "w", encoding="utf-8").write(new)
    print("  Cargo.toml")

# The members: the requirement on a workspace member, and nothing else.
for name in ("sumimi/Cargo.toml",):
    path = f"{root}/{name}"
    try:
        text = open(path, encoding="utf-8").read()
    except FileNotFoundError:
        continue
    new = re.sub(
        r'(?m)^((?:' + "|".join(members) + r') = \{[^}]*?version = )"0\.\d+\.\d+"',
        r'\1"' + version + '"',
        text,
    )
    if new != text:
        open(path, "w", encoding="utf-8").write(new)
        print(f"  {name}")

lock = f"{root}/Cargo.lock"
text = open(lock, encoding="utf-8").read()
new = re.sub(r'(name = "(' + "|".join(members) + r')"\nversion = )"0\.\d+\.\d+"',
              r'\1"' + version + '"', text)
if new != text:
    open(lock, "w", encoding="utf-8").write(new)
    print("  Cargo.lock")
PY

  note "the notes"
  local tag="v$version"
  if [ ! -f "$REPO_ROOT/.github/release-notes/$tag.md" ]; then
    printf 'The notes for %s are missing — write them before the tag.\n' "$tag"
    printf '(what this release brings · the numbers that were measured for it · what an instance has to do to upgrade)\n'
  fi

  note "the private repository"
  if [ -d "$PRIVATE_REPO" ]; then
    # The branch is the release's own — it is created once and then reused, so
    # a second `prep` on the same version must not fail on it.
    if git -C "$PRIVATE_REPO" rev-parse --verify "release/$tag" >/dev/null 2>&1; then
      git -C "$PRIVATE_REPO" checkout "release/$tag"
    else
      # **The base is the last release branch, not `main`.** The private
      # repository's `main` is not where the releases come from — v0.9.1's
      # work (the DuckDB bump, the dead code) was on its branch, so branching
      # from `main` would drop it again.
      base="main"
      # **The asterisk marks the current branch** ⇒ ⇒ ⇒ it has to go ⇒ ⇒ ⇒
      # (or the base is a name that is not a commit ⇒ ⇒ ⇒ and the branch is
      # not created ⇒ ⇒ ⇒).
      last="$(git -C "$PRIVATE_REPO" branch --list 'release/*' --sort=-v:refname \
        | head -1 | tr -d ' *')"
      if [ -n "$last" ]; then
        base="$last"
      fi
      printf '  the base is %s\n' "$base"
      git -C "$PRIVATE_REPO" checkout -b "release/$tag" "$base"
    fi
    python3 - "$PRIVATE_REPO" "$version" <<'PY'
import re, sys
root, version = sys.argv[1], sys.argv[2]
path = f"{root}/Cargo.toml"
text = open(path, encoding="utf-8").read()
open(path, "w", encoding="utf-8").write(
    re.sub(r'^version = "0\.\d+\.\d+"', f'version = "{version}"', text, count=1, flags=re.M))
lock = f"{root}/Cargo.lock"
text = open(lock, encoding="utf-8").read()
open(lock, "w", encoding="utf-8").write(
    re.sub(r'(name = "(sumimi|sumimi-pro)"\nversion = )"0\.\d+\.\d+"',
           r'\1"' + version + '"', text))
PY
    echo "  the branch release/$tag is there and carries $version"
  else
    printf '  the private repository is not at %s — skipped\n' "$PRIVATE_REPO"
  fi

  note "next"
  printf '  commit, then: scripts/release.sh tag %s\n' "$version"
}

# ------------------------------------------------------------------ tag
tag() {
  local version="${1:?the version, x.y.z}"
  local tag="v$version"

  [ "$(version_of)" = "$version" ] || die "the workspace says $(version_of), not $version"
  [ -f "$REPO_ROOT/.github/release-notes/$tag.md" ] || die "the notes are missing"
  git -C "$REPO_ROOT" diff --quiet || die "there are uncommitted changes"

  note "the tag in this repository"
  git -C "$REPO_ROOT" tag "$tag"
  git -C "$REPO_ROOT" push origin "$tag"
  printf '  pushed %s — the release and the container image are building\n' "$tag"

  note "the private repository"
  if [ -d "$PRIVATE_REPO" ]; then
    git -C "$PRIVATE_REPO" push origin "release/$tag" "$tag" \
      && printf '  pushed release/%s and %s\n' "$tag" "$tag"
  fi
}

# ----------------------------------------------------------------- mac
# **The macOS artefacts are built by the CI now** — on a Linux runner, with
# zig ⇒ ⇒ (the macOS runners are busy for hours: measured, the job waited
# fifteen minutes and never got one ⇒ ⇒ and the release job it blocks never
# ran ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
#
# **This command is the fallback** — for when that job is broken, or when the
# artefacts are wanted before the tag is pushed. It builds them **the same way
# the CI does** (zig, `scripts/macos-cross-build.sh`) and **checks them** with
# the two probes before anything is uploaded ⇒ ⇒ ⇒.
#
#   scripts/release.sh mac 0.15.0
#
# **The two names are the same file** — the program decides its mode by the
# name it was invoked under ⇒ ⇒ — and the extension (the httpfs one) is
# fetched for the engine the artefact is for ⇒ ⇒ ⇒.
mac() {
  local version="${1:?the version, x.y.z}"
  local tag="v$version"
  local repo="${REPO_ROOT}"
  local dist="${repo}/dist"

  note "the macOS artefacts (built with zig here, checked, uploaded to the page)"
  mkdir -p "$dist"

  bundle() {
    local target="$1" suffix="$2" alias="$3" extension="$4"
    local out="${dist}/sumimi-v${version}-${suffix}"
    rm -rf "$out" "$out.tar.xz"
    mkdir -p "$out"
    cp "${target}/sumimi" "$out/sumimi"
    ln -sf sumimi "$out/sumimi-server"
    ln -sf sumimi "$out/sumimi-client"
    cp -r "$repo/js" "$out/js"
    # **The documentation goes with it** — the instance serves `/docs` from
    # the directory beside the executable, and the copy in the binary is gone.
    cp -r "$repo/docs" "$out/docs"
    cp "$repo/LICENSE" "$repo/NOTICE" "$out/"
    # **No extension file** — the httpfs extension is only needed by a remote
    # cold tier, and it is downloaded when it is needed.
    tar cJf "${dist}/sumimi-v${version}-${suffix}.tar.xz" -C "$out" .
    # **The alias** — the same archive under the name the install page links
    # to, so `releases/latest/download/<name>` keeps working.
    cp "${dist}/sumimi-v${version}-${suffix}.tar.xz" "${dist}/sumimi-${alias}.tar.xz"
    printf '  %s\n' "${dist}/sumimi-v${version}-${suffix}.tar.xz"
  }

  # **The check** — the two probes: the Parquet one (the cold tier seals its
  # shards with it) and the extension one (the httpfs file is loaded at run
  # time ⇒ ⇒ and Parquet is inside the core ⇒ ⇒ so only this one covers the
  # `dlopen` path) ⇒ ⇒ ⇒.
  #
  # **The x86_64 ones run under Rosetta** — an Intel binary needs it on an
  # Apple Silicon machine ⇒ ⇒ ⇒.
  check() {
    local target="$1" suffix="$2" dir="$3"
    local runner=""
    case "$target" in
      x86_64-apple-darwin)
        if arch -x86_64 /usr/bin/true 2>/dev/null; then
          runner="arch -x86_64"
        else
          note "Rosetta is not installed ⇒ ⇒ the x86_64 artefacts are NOT checked"
          return 0
        fi
        ;;
    esac
    SUMIMI_EXTENSIONS_DIR="${dist}/sumimi-v${version}-${suffix}/extensions" \
      $runner "${dir}/parquet_probe" || die "the Parquet probe failed for ${target}"
    SUMIMI_EXTENSIONS_DIR="${dist}/sumimi-v${version}-${suffix}/extensions" \
      $runner "${dir}/ext_probe" || die "the extension probe failed for ${target}"
    note "the probes passed for ${target}"
  }

  # **One target** — build it with zig (the CI's command), bundle it, check it.
  build_one() {
    local target="$1" suffix="$2" alias="$3" extension="$4"
    local dir="${repo}/target/macos-cross"

    # **The build** ⇒ ⇒ — the same zig build the CI does ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    # `REUSE=1` skips it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (the artefact is already there ⇒ ⇒ ⇒
    # ⇒ ⇒ ⇒ ⇒ and only the bundling and the check are wanted) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if [ "${REUSE:-0}" = "1" ] && [ -f "${dir}/${target}/release/sumimi" ]; then
      note "reusing the ${target} artefact"
    else
      note "building ${target} with zig"
      "${repo}/scripts/macos-cross-build.sh" "$target" --target-dir "$dir"
    fi
    bundle "${dir}/${target}/release" "$suffix" "$alias" "$extension"

    note "checking ${target}"
    # **One target at a time** ⇒ ⇒ — the linker wrapper refuses to guess when
    # both architectures are set up ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    local triple
    case "$target" in
      aarch64-apple-darwin) triple=AARCH64_APPLE_DARWIN ;;
      x86_64-apple-darwin) triple=X86_64_APPLE_DARWIN ;;
    esac
    env "CARGO_TARGET_${triple}_LINKER=${repo}/scripts/zig-macos-linker.py" \
        ZIG_LINK_TARGET="$target" \
      cargo zigbuild --release --target "$target" -p sumimi \
        --example parquet_probe --example ext_probe --target-dir "$dir"
    check "$target" "$suffix" "${dir}/${target}/release/examples"
  }

  build_one "aarch64-apple-darwin" "Darwin-arm64" "macos-arm64" "osx_arm64"
  build_one "x86_64-apple-darwin" "Darwin-x86_64" "macos-amd64" "osx_amd64"

  note "uploading"
  gh release upload "$tag" \
    "${dist}/sumimi-v${version}-Darwin-arm64.tar.xz" \
    "${dist}/sumimi-macos-arm64.tar.xz" \
    "${dist}/sumimi-v${version}-Darwin-x86_64.tar.xz" \
    "${dist}/sumimi-macos-amd64.tar.xz" \
    --repo sumimi-dev/sumimi --clobber
  printf '  the page: https://github.com/sumimi-dev/sumimi/releases/tag/%s\n' "$tag"
}

# --------------------------------------------------------------- verify
verify() {
  local version="${1:?the version, x.y.z}"
  local tag="v$version"

  note "the release page"
  gh release view "$tag" --repo sumimi-dev/sumimi \
    --json assets --jq '.assets | length as $n | "  \($n) assets"' \
    || die "the release is not there yet"

  note "the container image"
  # The image's tags carry no "v" — the semver pattern drops it.
  #
  # **And it is checked the way a customer runs it** ⇒ ⇒ ⇒ — pull it, start
  # it, log in, create a site, post an event, ask the numbers ⇒ ⇒ ⇒ ⇒ — not
  # only `--version` ⇒ ⇒ ⇒ ⇒.
  ./scripts/check-image.sh "${tag#v}" \
    || die "the image does not pass its check — look at the container workflow"
}

case "${1:-}" in
  check) check ;;
  prep)  prep  "${2:-}" ;;
  tag)   tag   "${2:-}" ;;
  mac)   mac   "${2:-}" ;;
  verify) verify "${2:-}" ;;
  *) die "usage: $0 {check|prep|tag|verify} [version]" ;;
esac
