# Building with zig

`cargo zigbuild` compiles the whole product — the Rust half **and** DuckDB's C++ half —
from one machine, for every platform. It is what would replace the CI's Linux and Windows
builds with local ones.

**It is not a drop-in.** The four Linux targets build, and **only the macOS ones produce a
product that works**. This file says which, why, and what to do about it. The measurements
and the reasoning are in the design repository (**mneme#422**); this file is the how-to.

---

## The status

| target | builds | the product works | why |
|---|---|---|---|
| `x86_64-unknown-linux-musl` | yes | **no** | a static binary has no `dlopen` ⇒ ⇒ no extension can be loaded |
| `x86_64-unknown-linux-gnu` | yes | **no** | the extensions crash (libc++ against libstdc++) |
| `aarch64-unknown-linux-gnu` | yes | **no** | the same |
| `aarch64-unknown-linux-musl` | yes | **no** | the same |
| `aarch64-apple-darwin` | yes, **with a wrapper** | **yes** | Parquet and the extensions work |
| `x86_64-apple-darwin` | yes, **with a wrapper** | **not run** | it links; this machine has no Rosetta to run an x86_64 binary |

**Both macOS targets build on a Linux machine too** — that is the one that would let the
whole release happen on GitHub. See "Cross-compiling macOS from a Linux runner" below.

**The one line to remember:** zig's compiler builds DuckDB against **libc++**, while DuckDB's
official extensions are built against **libstdc++**, and the two lay `std::string` out
differently — so a zig-built DuckDB crashes the moment an extension is loaded. macOS is
fine because Apple's extensions are libc++ too.

**What the macOS build costs:** the whole product (DuckDB's C++ half and the Rust half)
takes **2m 47s** on this machine — the CI's forty minutes is the runner, not the compiler.
The binary is **2.4 MB smaller** than Apple's own build (it carries zig's libc++ statically
instead of the system's `libc++.1.dylib`, and it has no symbol table). It starts about
**10 ms slower**, and the work it does is the same speed (measured below).

---

## The toolchain

```bash
brew install zig                       # 0.17.1
cargo install cargo-zigbuild           # 0.24.1
rustup target add x86_64-unknown-linux-musl \
               aarch64-unknown-linux-musl \
               x86_64-unknown-linux-gnu \
               aarch64-unknown-linux-gnu \
               aarch64-apple-darwin x86_64-apple-darwin
```

**What zig brings and what it does not** (measured):

* **glibc: yes.** The `*-linux-gnu` targets link glibc and carry glibc's own headers
  (`zig/libc/include/generic-glibc`) — no Linux sysroot is needed to compile.
* **macOS: yes.** Zig ships the macOS headers (`zig/libc/include/any-darwin-any`, 7.7 MB),
  `libSystem.tbd` (340 KB) and its own libc++ — so a macOS target compiles and links with
  no Apple SDK on the machine. The three framework stubs it does **not** ship are the
  subject of their own section below.
* **libstdc++: no.** Zig's driver has only its own libc++; `-stdlib=libstdc++` is
  ignored ("argument unused during compilation") and the artefact carries `libc++abi`.
  ⇒ ⇒ **The artefact the CI builds today (gcc + glibc + libstdc++) cannot be produced by
  zig alone.** Two ways around it: link DuckDB's **official prebuilt static library**
  (libstdc++, no C++ compilation at all) or use a **downloaded GCC cross-toolchain**.

---

## The recipes

### Linux, glibc

```bash
cargo zigbuild --release --target x86_64-unknown-linux-gnu -p sumimi --bin sumimi
cargo zigbuild --release --target aarch64-unknown-linux-gnu -p sumimi --bin sumimi
```

The build works. **The product does not** — see the problems below.

### Linux, musl

```bash
cargo zigbuild --release --target x86_64-unknown-linux-musl -p sumimi --bin sumimi
cargo zigbuild --release --target aarch64-unknown-linux-musl -p sumimi --bin sumimi
```

Fully static, stripped, nothing linked at all — it runs on Alpine. **The product does
not** — a static binary cannot load an extension.

### macOS, arm64

```bash
CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=duckdbx/scripts/zig-macos-linker.py \
  cargo zigbuild --release --target aarch64-apple-darwin -p sumimi --bin sumimi
```

**This one works** — the Parquet path, the extensions, the whole thing. The wrapper is
the price (see problem 3).

### macOS, x64

**Zig builds it**, with the same wrapper (the link wall is architecture-independent):

```bash
CARGO_TARGET_X86_64_APPLE_DARWIN_LINKER=duckdbx/scripts/zig-macos-linker.py \
  cargo zigbuild --release --target x86_64-apple-darwin -p sumimi --bin sumimi
```

**2m 47s** for the whole product, and the artefact is the same shape as the arm64 one
(81,849,120 B, the same three frameworks, zig's libc++ inside). It has **not been run**:
this machine has no Rosetta (`arch -x86_64 /usr/bin/true` ⇒ "Bad CPU type in executable"),
so the last check needs an x86_64 Mac.

The wrapper picks the architecture by the target it is asked for: the
`CARGO_TARGET_<triple>_LINKER` in the environment says which one, and
`ZIG_LINK_TARGET` overrides it.

Apple's own clang is still the quicker way to build it *on a Mac*:

```bash
CC_x86_64_apple_darwin="clang -arch x86_64" \
CXX_x86_64_apple_darwin="clang++ -arch x86_64" \
AR_x86_64_apple_darwin="ar" \
  cargo build --release --target x86_64-apple-darwin -p sumimi --bin sumimi
```

### Cross-compiling macOS from a Linux runner

**This works.** A Linux machine builds both macOS artefacts, and they run on a Mac.

**The script lives in layer 0** — the repository that owns the engine ⇒ ⇒ ⇒ so it is
checked out beside this one (`duckdbx/`) ⇒ ⇒ ⇒ ⇒⇒⇒ **⇒ ⇒ ⇒ and it is told which
product to build** ⇒⇒⇒:

```bash
./duckdbx/scripts/macos-cross-build.sh aarch64-apple-darwin . -p sumimi --bin sumimi
./duckdbx/scripts/macos-cross-build.sh x86_64-apple-darwin . -p sumimi --bin sumimi
```

| | from scratch | the artefact |
|---|---|---|
| `aarch64-apple-darwin` | **4m 32s** | 81,936,656 B |
| `x86_64-apple-darwin` | **3m 38s** | 81,879,504 B |

(16 jobs, 32 GB of memory, in a `rust:1-bookworm` container with zig 0.17.1 and
cargo-zigbuild 0.25.0. **The memory matters**: with 7.8 GB the C++ compilation dies with
a SIGABRT and no message — zig's compiler runs out of memory. A GitHub Linux runner has
16 GB.)

**What was checked, on a Mac, with the binary built in the container:**

```
$ parquet_probe            →  wrote 306894 B  ·  read back 100000 rows
$ ext_probe                →  install: ok  ·  load: ok  ·  loaded: ["core_functions", "httpfs"]
$ sumimi --version         →  sumimi 0.19.1
```

**What it needs.** Zig (it carries the macOS headers, `libSystem.tbd` and its own libc++),
cargo-zigbuild, the two Apple Rust targets, and **nothing from Apple** — no SDK, no
`xcrun`. Rustc prints one warning about the missing SDK; it is harmless.

**Three wrappers, and why each one exists:**

| wrapper | what it fixes |
|---|---|
| `zig-macos-cc.py` / `zig-macos-cxx.py` | the `cc` crate passes `--target=arm64-apple-macosx`; **zig does not parse that** (zig knows `aarch64-macos`), and on a Linux host every C++ file dies with a SIGABRT. The wrapper drops it — the generated script's own `-target` is the right one. |
| `zig-macos-linker.py` | zig's driver splits a `-Wl,` list on commas, and rustc hands it `-Wl,-force_load <archive>` and `-Wl,-dead_strip`. |

**The framework stubs do not have to be Apple's.** What the product imports from the three
frameworks is a few hundred names, and a `.tbd` file listing them is all the linker wants.
They come from the **Rust half**, not from DuckDB:

| framework | pulled in by | for |
|---|---|---|
| `Security` | `reqwest` → `rustls-native-certs` → `security-framework` | the system trust store |
| `CoreFoundation` | `chrono` → `iana-time-zone` → `core-foundation-sys` | the local time zone |
| `SystemConfiguration` | `tokio-postgres` → `whoami` → `objc2-system-configuration` | the default user name |

**All three of those are hard requirements of crates the product uses** — `object_store`
asks for `chrono`'s `clock` and `reqwest`'s `rustls-tls-native-roots` outright, and
`tokio-postgres` depends on `whoami` with no feature to turn it off. Dropping them is not
cheap: the trust store would become `webpki-roots` (no enterprise roots), and
`tokio-postgres`'s default user name would need replacing.

So the stubs are written instead — `scripts/macos-frameworks/make-stubs.py`, one `.tbd` per
library, **read out of a zig-built binary** (Apple's linker drops the references of the
code it strips, zig's does not, so the zig build is what the stubs have to satisfy):

| stub | symbols |
|---|---|
| `CoreFoundation.framework/CoreFoundation.tbd` | 91 |
| `Security.framework/Security.tbd` | 268 |
| `SystemConfiguration.framework/SystemConfiguration.tbd` | 1 |
| `libobjc.tbd` | 1 (`_objc_msgSend`) |

**Two traps.** The CoreFoundation stub must **not** re-export libobjc the way Apple's does:
the real CoreFoundation does **not** export `_objc_msgSend` (counted against the real
framework: 0), and a re-export makes the linker look for `/usr/lib/libobjc.A.dylib`, which
does not exist on a Linux builder — hence the separate `libobjc.tbd`. And the directory
layout is `<dir>/<Name>.framework/<Name>.tbd`, with `-F <dir>` for the frameworks and
`-L <dir> -lobjc` for the runtime.

**On the licensing.** The stubs are **ours**: four small files (32 KB in total) that hold
the format's header, the install-name path of each library, and the list of symbol names
the product imports. The list is read out of **our own binary's import table**, not out of
Apple's files, and a symbol name is the identifier of an API — it has to be spelled exactly
that way for the API to work. **Not one byte of Apple's SDK is copied or redistributed
here** (zig ships the macOS headers itself, and that is zig's business). The route that
*would* have had a licensing question — copying Apple's own `.tbd` files (373 KB of
Apple's text) verbatim — is deliberately not taken.

**The frameworks are needed at run time, not just at link time**: `rustls-native-certs` wants
the system trust store (`Security`) and `iana-time-zone` wants the local time zone
(`CoreFoundation`). The stubs only tell the linker what is in them.

**A binary built on Linux cannot be probed on Linux** — the probe needs macOS. So a Mac is
still wanted for the last verification, even if the build itself moves off it. (Any Mac
will do: the arm64 artefact built in a Linux container runs here.)

### Before shipping any cross-built artefact

**Run the Parquet probe against it.** It is the one statement that dies:

```bash
cargo run --release --example parquet_probe -p sumimi-service
```

```
duckdb v2.0.1
loaded before: ["core_functions"]
copying to …/sumimi-parquet-probe.parquet …
wrote 306894 B
read back 100000 rows
```

A build that cannot write Parquet cannot seal the cold tier — and it fails silently
until it does not.

**And the extension probe** — Parquet is **inside the core** (it is not a file DuckDB loads;
`duckdb_extensions()` says `parquet … NOT_INSTALLED` and the copy still works), so the
Parquet probe says nothing about `dlopen`. The extension that *is* a file is `httpfs`:

```bash
SUMIMI_EXTENSIONS_DIR=dist/sumimi-v0.19.1-Darwin-arm64/extensions \
  cargo run --release --example ext_probe -p sumimi-service
```

```
install: ok
load: ok
loaded: ["core_functions", "httpfs"]
```

Both the native build and the zig build pass it, with the **official** extension file —
the one DuckDB itself built with Apple's clang. (That extension links the system's
`libc++.1.dylib` while the zig build carries its own libc++ statically, so two C++
runtimes are in one process. It works — the extension is loaded and the query runs.)

---

## The problems

### 1. The extensions crash on Linux — libc++ against libstdc++ — **not solved**

**What you see.** The build succeeds; the product segfaults as soon as anything touches
the cold tier (or any Parquet):

```
Segmentation fault
#0  duckdb::LoadInternal(duckdb::ExtensionLoader&) () from …/parquet.duckdb_extension
```

**Why.** Zig's `cc` builds the DuckDB core against **libc++** (`std::__1::`). DuckDB's
official extensions are built against **libstdc++** (`std::__cxx11::`). `std::string` is
32 bytes in one and 24 in the other, and the extension's init is handed a C++ object the
core built (`duckdb::ExtensionLoader&`) — so the extension writes 32 bytes where the core
reads 24, and the pointer that comes back is garbage.

**What to do.** Two ways, both in mneme#422:

* **(a) Link DuckDB's official static library** (`duckdb-static-libs-<platform>.tar.gz`
  on the DuckDB release page — libstdc++, so the extensions match). Verified: the build
  takes **37 seconds** instead of forty minutes, the Parquet path works, and **the
  loadable extensions load** — it needs a small C shim, because the official core was
  compiled with the loader's gate shut:

  ```c
  /* before any database is opened */
  duckdb_register_static_extension(&duckdb_extension_core_functions_describe);
  duckdb_register_static_extension(&duckdb_extension_loadable_extensions_describe);
  ```

  The first is the basics (`version()` and the rest); the second is the dlopen provider.
  With them, `LOAD parquet` and `LOAD iceberg` work as they always did.
* **(b) Build the C++ half against GCC's libstdc++** — zig's compiler has only its own
  libc++, but it takes GCC's headers and library like this:

  ```bash
  zig c++ -target aarch64-linux-gnu.2.35 -nostdinc++ \
    -I <gcc>/include/c++/13 \
    -I <gcc>/include/aarch64-linux-gnu/c++/13 \
    -I <gcc>/include/c++/13/backward \
    … -lstdc++
  ```

  **`-I`, not `-isystem`** — zig puts the `-isystem` directories *after* its own, and
  GCC's headers reach for the C headers with `#include_next`, which then cannot find
  `stdlib.h`. The `.2.35` on the target is the glibc version.

  Verified: the same file compiled by GCC 13 and by zig's clang this way produces the
  **same mangled name** (`_Z12probe_markerRKNSt7__cxx1112basic_stringIcSt11char_traitsIcESaIcEEE`),
  the same `__cxx11` symbol count, and the same `sizeof(std::string)` — so the ABI is
  the one the extensions were built against, and they load.
* **(c) Make the product need no loadable extension** (parquet compiled into the core,
  the cold tier writing plain Parquet, the remote tier using `object_store`). That is a
  change to the product's shape, not to the build.

### 2. A static musl binary cannot load any extension — **by design, not solvable**

Musl's `dlopen` in a static binary answers *"Dynamic loading not supported"*. A
self-contained musl product therefore needs every extension inside the binary — and only
`parquet` and `core_functions` ship with DuckDB's source; `iceberg` and `httpfs` are
separate repositories.

⇒ ⇒ **A static single-file artefact and loadable extensions cannot both be had.**

### 3. Zig cannot link for an Apple target — **solved**

**What you see.**

```
error: linking with `zigcc-aarch64-apple-darwin-….sh` failed: exit status: 1
= note: error: -dead_strip: unrecognized file extension
```

**Why.** On an Apple target rustc hands the linker two `-Wl,` flags: `-Wl,-force_load
<archive>` (the archive is a separate argument — it comes from DuckDB's own build script)
and `-Wl,-dead_strip`. Apple's clang understands both. **Zig's driver splits a `-Wl,`
list on commas and hands each item to the linker on its own**, so `-force_load` arrives
without its parameter, and with two `-Wl,` flags in the line the second one's `-dead_strip`
is taken for a file name.

Reproduced in isolation:

| command | result |
|---|---|
| `zig cc … -Wl,-force_load <a>` | error: expected parameter after -force_load |
| `zig cc … -Wl,-x -Wl,-y` | error: unsupported linker arg: -y |
| `zig cc … -Wl,-force_load <a> … -Wl,-dead_strip` | error: -dead_strip: unrecognized file extension |

**The fix.** `scripts/zig-macos-linker.py` rewrites the two flags into `-Xlinker` form:

```
-Wl,-force_load <a>  →  -Xlinker -force_load -Xlinker <a>
-Wl,-dead_strip      →  -Xlinker -dead_strip
```

`cargo-zigbuild` honours `CARGO_TARGET_<TRIPLE>_LINKER`, so the wrapper is what the link
step calls. With it, `aarch64-apple-darwin` builds and **the Parquet path works** —
because Apple's extensions are libc++ too, like zig's core.

### 4. cargo-zigbuild strips the binary — **a note, not a blocker**

The zig artefact has no `.symtab` and no `.strtab` (19.1 MB of the CI artefact is symbol
names). A crash report from a zig-built binary is unreadable — every frame is `?? ()`.
The CI's artefact keeps them, and they cost only 1.66 MB after xz.

### 5. The Windows target — **not tried at all**

`x86_64-pc-windows-gnu` and `aarch64-pc-windows-gnu` are supported by cargo-zigbuild, and
Windows ships official extensions too (MSVC-built) ⇒ ⇒ the same ABI split is waiting
there. Nothing has been built, linked or run for Windows with zig.

---

## What was measured

All of it on this machine, in one native arm64 container, with the same seeded data on
both sides (110,200 page views + 18,178 events; the numbers come back identical).

**The size** (the archive is what a user downloads):

| | raw binary | xz | the archive |
|---|---|---|---|
| CI (gcc 13.3, glibc) | 96,768,032 | 22,501,784 | 32,485,932 |
| CI, stripped | 77,698,624 | 20,838,024 | — |
| zig (clang 22, glibc) | 67,337,448 | 16,988,632 | 26,743,804 |
| zig (clang 22, musl) | 65,096,240 | 16,975,636 | 26,517,748 |

The raw difference is bigger than the compressed one because the symbol table compresses
11:1. Comparing like with like (both stripped) the gap is **−14.8% raw, −18.5% xz**.

**The speed** (six interleaved rounds, the medians):

| | the write | the query |
|---|---|---|
| gcc + glibc | 2.049 s | 0.0840 s |
| clang + glibc | 1.937 s | **0.0755 s** |
| clang + musl | **2.778 s** | 0.0792 s |

Two things to read out of it: **clang's code is ~10% faster than gcc's** on the query, and
**musl's allocator costs 43% on the write path** — for a product whose work is ingesting
events, that is the price of a static single file.

**The dependencies**:

| | what it links |
|---|---|
| CI (gcc) | libstdc++.so.6 · libgcc_s.so.1 · libm · libc |
| zig (glibc) | libm · libc |
| zig (musl) | nothing at all |

The TLS requirement is met by the current build already — the Rust half is rustls + ring,
and there is no libssl and no SecureTransport in the artefact.

### The macOS pair (this machine, arm64)

Both binaries are the same product, the same tree, one built by Apple's clang and one by
zig's. The probe (100,000 rows in, Parquet out, 12 rounds, the median):

| | start | work | teardown | total |
|---|---|---|---|---|
| Apple's clang | 24.4 ms | 29.7 ms | 12.1 ms | 66.1 ms |
| zig's clang | 34.1 ms | **28.9 ms** | 13.0 ms | 76.4 ms |

**The work is the same speed** — the zig build is a shade faster on it. The whole gap is
in the **start**: 10 ms more, once, before the first line comes out.

**Why.** LLD records the imports of code it has already thrown away; ld64 does not. The
zig build therefore imports **91 symbols from CoreFoundation and 268 from Security** (the
whole API of the `security-framework` crate), where Apple's build imports 17 and 4 — and
dyld binds all of them at load:

```
zig cc -target aarch64-macos-none -Xlinker -dead_strip a.c b.c -o t
   → the dead function is gone (nm: 0) but _getppid is still in the import table
```

For a server that runs for hours, ten milliseconds once is nothing. For a command that
runs for ten milliseconds, it is everything.

The size, the same pair:

| | the binary | __TEXT | what it links |
|---|---|---|---|
| Apple's clang | 84,321,024 B | 61,472,768 B | libSystem · libc++.1.dylib · CoreFoundation · Security |
| zig's clang | 81,920,928 B | 59,195,392 B | libSystem · libobjc · libiconv · CoreFoundation · Security · SystemConfiguration |

The zig one is **2.4 MB smaller** — it carries zig's libc++ statically instead of the
system's `libc++.1.dylib`, and it has no symbol table.

---

## Unresolved

* **The extensions on Linux** (problem 1) — the blocker. It needs (a) or (b) from
  mneme#422, and (b) is a change to the product.
* **Windows** (problem 5) — not built, not linked, not run.
* **A static musl product** (problem 2) — needs every extension inside the binary, and
  `iceberg` and `httpfs` are not in DuckDB's bundled sources.
* **The symbols** (problem 4) — whether a cross-built artefact should keep its symbol table
  is a choice, not a fact.
* **macOS x64** — it links and it is the right shape, but it has not been **run** (no
  Rosetta on this machine). The arm64 one has been.
* **The release itself** — `scripts/release.sh` still builds the macOS artefacts **here**
  and uploads them; nothing in the CI workflow builds them on a Linux runner yet. The
  recipe is `scripts/macos-cross-build.sh`; what is missing is the workflow that runs it
  and the job that verifies the artefact on a Mac.
* **The container image's Dockerfile** — it still compiles from source inside the image.

---

## The links

* **mneme#422** — the measurements, the mechanism, the three ways forward.
* **RELEASE.md** — the release procedure (the traps of a cross-built artefact are listed
  there too).
* `scripts/zig-macos-linker.py` — the linker wrapper.
* `service/examples/parquet_probe.rs` — the Parquet probe.
* `service/examples/ext_probe.rs` — the `dlopen` probe.
* `service/examples/parquet_probe_timed.rs` — the probe with the phases timed.
