# Releasing Sumimi

**One version, two repositories, six artefacts, one container image.**

This is the whole procedure. It is written down so that a release is a command, not a
question — `scripts/release.sh` runs the mechanical parts, and everything below says
what it does and where it can go wrong.

---

## What a release is

| | |
|---|---|
| **the public repo** (`sumimi-dev/sumimi`) | the tag `v0.9.0`, the release page, the six artefacts, the container image |
| **the private repo** (`sumimi-dev/sumimi-pro`) | the branch `release/v0.9.0`, the tag `v0.9.0`, **the same version number** |
| **the tracker** | `@sumimi/tracker` on npm and `@ljh/sumimi` on JSR — published by their workflows when their own version changes (it is `0.3.0` and it changes only when the tracker does) |
| **crates.io** | **part of a release** — the three crates (`sumimi-service`, `sumimi-cli`, `sumimi`) are published at the **same version** as the product, by `publish.yml` when the tag is pushed |

---

## The steps

### 0 · Before the tag — the four checks

```bash
cargo metadata --locked --format-version 1 >/dev/null   # the lock file is in sync
cargo test --workspace                                   # green
cargo clippy --workspace --all-targets -- -D warnings    # clean
ls .github/release-notes/v0.9.0.md                       # the notes exist
```

**The lock file check is the one that killed a release.** The v0.8.0 container image was
never built: `cargo build --locked` inside the Dockerfile refused to touch a lock file
that did not match the workspace, so the workflow failed and `:latest` stayed on v0.7.0.
**Check it before the tag, not after.**

### 1 · The version

```bash
scripts/release.sh prep 0.9.0
```

It writes the version into the workspace `Cargo.toml` and into the `Cargo.lock`
entries of the workspace members, and tells you the notes file is missing if it is.

### 2 · The notes

`.github/release-notes/v0.9.0.md` — what this release brings, with the numbers that
were measured for it, and what an instance has to do to upgrade. **The notes are the
release's own text**: the tag's name is the version and the workflow picks the notes
up from that file.

### 3 · The tag — this starts everything

```bash
git tag v0.9.0 && git push origin v0.9.0
```

The tag push triggers three workflows:

| workflow | what it makes | how long |
|---|---|---|
| **Release** (`.github/workflows/release.yml`) | the six artefacts (macOS, Linux, Windows × arm64/x64) and the release page | ~30 min (each runner compiles DuckDB) |
| **The container image** (`publish-container.yml`) | `ghcr.io/sumimi-dev/sumimi:<version>` and `:latest` | ~5 min |
| **The crates** (`publish.yml`) | the three crates on crates.io, at the same version | ~30 min (the verify build compiles DuckDB) |

**The crates go out with the tag** ⇒ ⇒ ⇒ one version, one place ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒
the debt that was there — the crates on crates.io at `0.3.x` while the product
was at `0.22.0` — is gone, and it does not come back** ⇒⇒⇒.

### 4 · The private repo — the same version, a branch of its own

```bash
git -C ../sumimi-pro checkout -b release/v0.9.0 main
# the version follows the product's
git -C ../sumimi-pro tag v0.9.0 && git -C ../sumimi-pro push origin release/v0.9.0 v0.9.0
```

**The two repositories report the same version number** — the product's version, not a
number of their own.

### 5 · The numbers — every release, every artefact

```bash
scripts/measure-artefact.sh aarch64-apple-darwin target/aarch64-apple-darwin/release/sumimi
scripts/measure-artefact.sh x86_64-apple-darwin target/x86_64-apple-darwin/release/sumimi
```

Each prints one markdown row ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **and the row goes into
[`ARTEFACTS.md`](ARTEFACTS.md)**, the ledger ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**Three numbers, every release** ⇒ ⇒ — the size (raw and compressed), the
whole run (the process, five times, the median), and the two probes' results
⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ so a release that is worse than the last one is
visible in one line** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**The thresholds** ⇒ ⇒ — bigger by more than 5%, or a slower start by more
than 50 ms, or a probe failing once ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
look at it** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

### 6 · Verify — before telling anyone

```bash
gh release view v0.9.0 --repo sumimi-dev/sumimi            # the page and the six assets
docker run --rm ghcr.io/sumimi-dev/sumimi:0.9.0 --version # the image really runs
```

**The image's tags carry no `v`**: the semver pattern drops it, so the tags are `0.9.0`,
`0.9` and `latest`. `ghcr.io/sumimi-dev/sumimi:v0.9.0` does not exist.

**The image is amd64 only** — the container workflow builds it on an x64 runner, so on an
arm64 host (half the cheap VPS plans, and every Apple Silicon machine) the pull fails and
the **one-file install is the one that works**. Building the arm64 image too means a
matrix over the native arm64 runner and merging the two manifests with
`docker buildx imagetools create` — that is the next thing to do to the workflow.

---

## The local fast path

**The release does not have to wait for CI** (six runners each compiling DuckDB from
source is half an hour of wall clock). The macOS artefacts can be built **here**, with
the same zig build the CI uses (`scripts/release.sh mac <version>`) — it checks them with
the two probes before uploading ⇒ ⇒ ⇒.

**The traps** — three, and the first one is the reason the Linux artefacts are **not**
built with zig:

1. **A zig-built DuckDB on Linux must not be shipped.** It **segfaults the moment a
   DuckDB extension is loaded** — the cold tier's sealing (`COPY … TO … FORMAT PARQUET`)
   dies in `duckdb::LoadInternal` inside the extension. The reason is the **C++ ABI**:
   zig's `cc` builds the core against **libc++** (`std::__1::`), while DuckDB's official
   extensions are built against **libstdc++** (`std::__cxx11::`) — and `std::string` has
   a different layout in the two, so the extension's `ExtensionLoader` writes 32 bytes
   where the core reads 24, and the pointer it gets back is garbage. The Rust half is
   fine; the C++ half is not. **Build the Linux ones in the target architecture's
   container** (`docker run --platform linux/arm64 …
   public.ecr.aws/docker/library/ubuntu:24.04` — **this machine does not reach Docker
   Hub; the ECR images are the ones that work**), or wait for the CI.
2. **A static musl build cannot load any extension at all** — musl's `dlopen` in a
   static binary answers *"Dynamic loading not supported"*. A self-contained musl
   product needs every extension inside the binary.
3. **Windows only comes from CI** — `windows-msvc` needs Microsoft's libraries and
   `windows-gnu` needs the runtime bundled.

**`cargo zigbuild` needs two wrappers for an Apple target** — rustc hands the linker
`-Wl,-force_load <archive>` and `-Wl,-dead_strip`, and zig's driver splits a `-Wl,` list
on commas, so the link dies with *"unrecognized file extension"*; `scripts/zig-macos-linker.py`
rewrites the two flags into `-Xlinker` form. And the `cc` crate passes the target the way
Apple's clang wants it (`--target=arm64-apple-macosx`), which **zig does not parse** —
`scripts/zig-macos-cc.py` and `scripts/zig-macos-cxx.py` drop it. With those, **both**
macOS targets build and **the product runs, Parquet and all**.

**The macOS artefacts are built on a Linux runner now** — `scripts/macos-cross-build.sh`
does it, and nothing from Apple is needed on that machine (zig carries the macOS headers
and `libSystem.tbd`; `scripts/macos-frameworks` carries the three framework stubs the
product links). The workflow's matrix has the two macOS entries (`cross: true`) ⇒ ⇒ ⇒
**one tag, six jobs, one release page** ⇒ ⇒ ⇒ — no macOS runner, no hand-built upload ⇒ ⇒ ⇒.

**Before a cross-built artefact is shipped, run the Parquet probe against it** — it is
the statement that dies:

```bash
cargo run --release --example parquet_probe -p sumimi-service
```

**Keep the CI workflow** — it is the fallback and the only source of the Windows
artefacts. It is not the only path.

**`ZIGBUILD.md` is the record of the cross-build** — the toolchain, the recipes that
work, the five problems (with what each one is and how it was fixed), and the ones that
are still open.

### The private edition has no runner

**The private repository's Actions never start a job** — the job is created and fails in
two seconds, with no runner (`runner_id: 0`). So the private edition's artefacts are
built here, and uploaded by hand:

```bash
cargo build --release -p sumimi-pro --bin sumimi-pro-server          # arm64, native
CC_x86_64_apple_darwin="clang -arch x86_64" \
CXX_x86_64_apple_darwin="clang++ -arch x86_64" \
AR_x86_64_apple_darwin="ar" \
  cargo build --release --target x86_64-apple-darwin -p sumimi-pro --bin sumimi-pro-server
gh release create v0.9.1 --repo sumimi-dev/sumimi-pro --title "Sumimi Pro v0.9.1" \
  --notes-file .github/release-notes/v0.9.1.md dist/sumimi-pro-*.tar.xz
```

**The private edition's artefacts are built here, not on a runner** — its Actions never
start a job (the job is created and fails in two seconds, with no runner) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ and they are uploaded by hand ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**The x64 one uses Apple's own clang** (`-arch x86_64` on the C and C++ compilers) and
the arm64 one is native ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**And the bundle's two aliases must be symlinks** — `cp -r` on macOS dereferences them,
and the archive then carries the binary twice (55 MB instead of 24 MB).

---

## The traps that cost us a release

| the trap | what it did |
|---|---|
| **the lock file out of sync at the tag** | the v0.8.0 container image was never built; `:latest` stayed on v0.7.0 |
| **a zig-built DuckDB on Linux** | segfaults when an extension is loaded — libc++ against libstdc++ ⇒ the artefact is broken and nothing says so |
| **the version in one repository only** | the two repositories report different versions |
| **the notes written after the tag** | the release page falls back to a bare file list |
| **the prep script rewriting a dependency's version** | `object_store` is 0.12.5 and the script wrote 0.9.1 over it ⇒ the lock file no longer matched the workspace, and the container build would have refused |
