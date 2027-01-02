---
title: Your program won't start on macOS 15 — the engine borrows the host's C++ runtime and that one lacks a symbol
description: Your program can fail to start on macOS 15 and the error names a symbol, not your code. Why, what the fix costs (408 KB), two commands to check yours.
nav: The macOS floor
date: 2026-12-25
date_label: 25 December 2026
read: 9 min read
lede: **On macOS 15 a program can fail before it starts, and the error does not point at the
                line you got wrong.** We found the cause, measured what the fix costs, and give you two commands that
                decide whether your own binary is affected.
---

- **Who is affected:** downstream developers building macOS applications on
  the DuckDB engine package we publish, **when they ship to macOS 15** — that
  runtime has no `std::__1::__hash_memory`, while macOS 26 and 27 do.
- **Who is not affected:** Sumimi itself, Linux self-hosting, and the browser.
  Sumimi's macOS build was exercised on macOS 15.7.7: it wrote a database, read
  it back and answered queries.
- **Where it stands:** the cause is confirmed, **the fix costs 408 KB on the
  package** (about 3%), the fix is decided, and **none of it is in a release
  yet**; the tracking issue and the acceptance list are in [duckdbx #3](https://github.com/sumimi-dev/duckdbx/issues/3).
- **What to do today, without waiting for a release:** build the engine
  yourself with the `bundled` feature, or link with zig — zig links its own libc++
  statically, so the runtime ends up inside your binary.

**This one is for the people who ship the binary, not the ones who run the
service.** If you link our prebuilt engine package, the `minos` it declares and
the C++ runtime it needs are your problem. If you only run the product, our
own macOS build is already verified (the third bullet above) and this article
does not apply to you.

## One command reproduces it: what a program that will not start looks like

We publish a built DuckDB engine to save compilation time: the C++ build is
**91–95% of the whole build** — 2 minutes 24 seconds on a 16-core Mac, 11.5
to 20.8 minutes per target in CI. The package carries the engine archive and
the link instructions, and a downstream developer links it as written.

Reproduce with the arm64 package from the `duckdb-2.0.1` release, with the deployment
target written out explicitly:

```bash
pkg=duckdb-2.0.1-aarch64-apple-darwin
curl -sLO https://github.com/sumimi-dev/duckdbx/releases/download/duckdb-2.0.1/$pkg.tar.xz
tar xJf $pkg.tar.xz
clang -O2 -mmacosx-version-min=15.0 -I $pkg cprog.c $pkg/libduckdb_static.a \
  -Wl,-force_load,$pkg/libduckdb_static_extension_autoregister.a \
  -lc++ -o cprog
./cprog
```

It did not start. dyld said:

```text
dyld[8554]: Symbol not found: __ZNSt3__113__hash_memoryEPKvm
  Referenced from:  /private/tmp/vmchk/cprog_min15
  Expected in:      /usr/lib/libc++.1.dylib
```

Both architectures behaved the same way: arm64 failed natively, x86_64 failed
under Rosetta. A Rust program linking the same package fails later — the
symbol is bound lazily on that path, so the program loads and then dies on the
first call. Either way it does not run.

**When you see a `Symbol not found` for a `std::__1::` symbol, look at the C++ runtime's version
before you look at your own code.**

## Three layers, one cause: the missing symbol, the runtime borrowed from the wrong place, the floor that got away

**Three layers, one cause: the package links the host's runtime, and the
host's runtime decides the oldest macOS it runs on.** The `minos 15.0` the package
writes is not the version it can actually run on — a build machine is newer
than the user's, and that hides a whole class of defects.

### One: the engine depends on a symbol macOS 15 does not provide

DuckDB is written in C++. The engine archive carries **66 undefined
references**, all of them to `std::__1::__hash_memory`, an internal symbol of the C++ standard
library:

```bash
nm -u libduckdb_static.a | grep __hash_memory | wc -l
# 66
```

Both the arm64 and the x86_64 archive have 66. The macOS 26 and 27 SDKs export
the symbol; the macOS 15 runtime does not. Being an internal symbol of libc++,
it draws no complaint at compile time — the copy is missing at run time.

### Two: the link configuration borrows the host's runtime

The package's `link.txt` lists the two archives, and the C++ runtime is added by the
crate's build script (`cargo:rustc-link-lib=dylib=c++` on macOS) — that is, **dynamically linked against
the host system's runtime**.

This is not a missing line: the `-lc++` is in the reproduction above and it still
crashes. The question is where that runtime comes from. The libc++ of macOS 15
does not have `std::__1::__hash_memory`; the one in macOS 26 and 27 does. Whether the downstream
developer chose it or not, they end up with the host's copy.

### Three: so the package no longer decides how old a macOS it runs on

The engine is not at fault; the runtime is the variable. The oldest macOS this
package works on is in fact decided by the C++ runtime on the downstream
machine, not by the `minos 15.0` the package advertises. The failure looked like a
version problem and was a link configuration problem.

**Look at the deployment target first, then the SDK, then run it once on the
old system — one virtual machine is enough.**

### Four: why our CI did not catch it

Our macOS products are cross-compiled on Linux with zig, and zig links its own
libc++ statically. The internal build path and the downstream build path are
not the same path: the first runs on macOS 15, the second does not. CI
verified the first.

**Our macOS products are cross-compiled on Linux with zig, which links its
own libc++ statically — CI verified a path the downstream never takes; the
failure appeared on a macOS 15.7.7 machine.** A build machine newer than your
users' machines hides a whole class of defects, and the `minos 15.0` a package declares
is not the version it actually runs on.

## macOS 15 looks old, and it is the version we support

| Version | Name | Year | What it is |
| --- | --- | --- | --- |
| **15** | Sequoia | 2024 | The oldest version we support. A large share of active users are still on it (roughly a fifth by industry estimates — not a measurement of ours). |
| **26** | Tahoe | 2025 | The first release named after its year, with the Liquid Glass look. |
| **27** | Golden Gate | 2026 | The current newest version. |

Two details caused the misreading:

- **The numbering skips.** macOS 16 through 25 never existed. 15 and 26 are
  adjacent releases, and the numbers make them look eleven apart — we nearly
  raised our floor to 26 for that reason.
- **The kernel has its own numbering.** macOS 15 is Darwin 24, macOS 26 is
  Darwin 25. When a tool prints "25.5", that is the kernel of macOS 26; there is
  no macOS 25.

**macOS 16 through 25 never existed, and macOS 15 is Darwin 24.** We support
macOS 15 and newer; macOS 14 and older are not supported.

## What the fix costs: 408 KB, and nothing else moves

The package carries the C++ runtime, and the link instructions stop asking the
downstream to link the host system's runtime.

| File | Bytes | xz-compressed |
| --- | --- | --- |
| `libc++.a` | 2,568,600 | 329,664 |
| `libc++abi.a` | 612,574 | 78,376 |
| **Together** | **3,181,174** | **408,040** |

The package grows by 408 KB — the sum of the two archives compressed on their
own; a single xz stream over both would be smaller — about three percent of a
13.6 MB package. The size of the product that links it barely moves: the
binaries we ship already carry a C++ runtime inside them. Putting the runtime
in the binary is not a size disaster either: one source program linked two
ways came out at 61,170,184 bytes with Apple's linker and 59,174,432 bytes
with zig — the two differ in more than the runtime (different linkers and link
modes), so the gap cannot be attributed to the runtime alone.

The fix is verifiable: the runtime we would ship is built from LLVM's libc++
sources by the build toolchain, and that `libc++.a` does export the symbol — `nm -g libc++.a | grep -c __hash_memory`
gives 63. No licence comes with it: no Apple SDK is redistributed. macOS 26
and 27 behave exactly as they do now.

The pipeline improvement goes with it. **Every package passes a seven-step
release checklist**:

1. `files` — every file a product needs is in the package
2. `c-link` — the C probe links: the package says what it needs, and that is enough
3. `c-run` — the C probe runs: it writes a Parquet file and reads it back
4. `rust-link` — the Rust probe links: the product's side, and rustc's link is not the C
  one
5. `rust-run` — the Rust probe runs with the network taken away, so what works travels
  with the package
6. `archive` — the archive is in the format the platform's linker reads
7. `size` — the product that links the package is within its size limit

**The machine decides how much of it it can do**: a machine with the
target's toolchain can *link* (steps 2, 4, 6); only the target's machine can
*run* it (steps 3, 5). A Linux builder cannot run macOS binaries, so the two
macOS packages shipped with five of the seven steps done. A macOS 15.7 virtual
machine now runs both, and the next release of the macOS packages is the first
to complete all seven.

**The package grows by 408 KB — 3,181,174 B of archives, 408,040 B after xz —
about 3% of a 13.6 MB package, and the product that links it barely moves; no
licence is involved and the older systems come back into reach.**

## Two commands tell you whether your binary is affected

```bash
otool -L your-binary | grep libc++      # output: it borrows the system C++ runtime
nm -u your-binary | grep __hash_memory  # output: it owes the symbol, and will not start on macOS 15
```

Only when both commands print nothing is the runtime inside the binary. Then
check which system you targeted:

```bash
otool -l your-binary | grep -A4 -E "LC_BUILD_VERSION|LC_VERSION_MIN_MACOSX"
```

- In `LC_BUILD_VERSION`, `minos` is the compiler deployment target — the oldest macOS you claim to
  support — and `sdk` is the SDK the binary was compiled against.
- Older Xcodes write `LC_VERSION_MIN_MACOSX` with different field names (`version` and `sdk`); an empty
  output is not "no problem".

dyld's "built for macOS 27.3 which is newer than running OS" names the
**minos**, not the sdk, and it is a note rather than a refusal — what
stopped the program was the missing runtime symbol. A binary built with an
explicit `-mmacosx-version-min=15.0` does not get that note at all.

**`minos` is the deployment target and `sdk` what it was compiled against; dyld's
"built for macOS 27.3 which is newer than running OS" names the `minos`, and it is
a note, not the refusal.**

## Do this now: two ways, no need to wait

If some of your users are on macOS 15, do two things today: find out on which
system the binary you ship stops starting (the two commands above are enough),
and put an old system into your release pipeline.

If you build on the DuckDB engine package we publish, do not ship to macOS 15
today — but you do not have to wait:

- **Build the engine yourself** — the `bundled` feature, where the symbols match the
  SDK on your own machine:

  ```bash
  # Cargo.toml
  duckdb = { package = "duckdbx", version = "0.1", features = ["bundled"] }
  ```
- **Link with zig** — zig links its own libc++ statically, so the runtime ends
  up inside the binary:

  ```bash
  cargo zigbuild --release --target aarch64-apple-darwin
  ```

  That is how we build the macOS products we ship; sumimi 0.22.0 was exercised
  on macOS 15.7.7.

The fix and its acceptance list are in [duckdbx #3](https://github.com/sumimi-dev/duckdbx/issues/3): the next release of the package
carries the C++ runtime and completes all seven checklist steps.

---

**About this article.** Except for the two CI timings, all of the data was measured
      on the floor machine: the engine package from the `duckdb-2.0.1` release, and a
      macOS 15.7.7 virtual machine (arm64, with Rosetta). The line that adds `-lc++` is
      in [sumimi-dev/duckdbx](https://github.com/sumimi-dev/duckdbx)'s
      `crates/duckdbx/build.rs`; the seven checklist steps are in that repository's
      `scripts/harvest-duckdb.sh`; the fix and its acceptance list are in
      [issue 3](https://github.com/sumimi-dev/duckdbx/issues/3). Third-party names are
      referenced nominatively.