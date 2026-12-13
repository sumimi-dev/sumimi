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
members = ("sumimi", "sumimi-cli", "sumimi-service", "sumimi-pro")

# The workspace's own version: the one in `[workspace.package]`.
path = f"{root}/Cargo.toml"
text = open(path, encoding="utf-8").read()
new = re.sub(r'(?m)^version = "0\.\d+\.\d+"', f'version = "{version}"', text, count=1)
if new != text:
    open(path, "w", encoding="utf-8").write(new)
    print("  Cargo.toml")

# The members: the requirement on a workspace member, and nothing else.
for name in ("sumimi/Cargo.toml", "cli/Cargo.toml", "service/Cargo.toml"):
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
    re.sub(r'(name = "(sumimi|sumimi-cli|sumimi-service|sumimi-pro)"\nversion = )"0\.\d+\.\d+"',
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
  docker run --rm "ghcr.io/sumimi-dev/sumimi:${tag#v}" --version \
    || die "the image does not run — look at the container workflow"
}

case "${1:-}" in
  check) check ;;
  prep)  prep  "${2:-}" ;;
  tag)   tag   "${2:-}" ;;
  verify) verify "${2:-}" ;;
  *) die "usage: $0 {check|prep|tag|verify} [version]" ;;
esac
