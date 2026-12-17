# Building with zig

`cargo zigbuild` compiles the whole product — the Rust half **and** DuckDB's C++ half —
from one machine, for every platform. It is what would replace the CI's Linux and Windows
builds with local ones.

**It is not a drop-in.** Three of the five targets build, and one of those produces a
product that works. This file says which, why, and what to do about it. The measurements
and the reasoning are in the design repository (**mneme#422**); this file is the how-to.

---

## The status

| target | builds | the product works | why |
|---|---|---|---|
| `x86_64-unknown-linux-musl` | yes | **no** | a static binary has no `dlopen` ⇒ ⇒ no extension can be loaded |
| `x86_64-unknown-linux-gnu` | yes | **no** | the extensions crash (libc++ against libstdc++) |
| `aarch64-unknown-linux-gnu` | yes | **no** | the same |
| `aarch64-unknown-linux-musl` | yes | **no** | the same |
| `aarch64-apple-darwin` | yes, **with a wrapper** | **yes** | the Parquet path works |
| `x86_64-apple-darwin` | with Apple's clang | yes | zig cannot link for an Apple target at all |

**The one line to remember:** zig's compiler builds DuckDB against **libc++**, while DuckDB's
official extensions are built against **libstdc++**, and the two lay `std::string` out
differently — so a zig-built DuckDB crashes the moment an extension is loaded. macOS is
fine because Apple's extensions are libc++ too.

---

## The toolchain

```bash
brew install zig                       # 0.17.1
cargo install cargo-zigbuild           # 0.24.1
rustup target add x86_64-unknown-linux-musl \
               aarch64-unknown-linux-musl \
               x86_64-unknown-linux-gnu \
               aarch64-unknown-linux-gnu
```

**What zig brings and what it does not** (measured):

* **glibc: yes.** The `*-linux-gnu` targets link glibc and carry glibc's own headers
  (`zig/libc/include/generic-glibc`) — no Linux sysroot is needed to compile.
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
CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=scripts/zig-macos-linker.py \
  cargo zigbuild --release --target aarch64-apple-darwin -p sumimi --bin sumimi
```

**This one works** — the Parquet path, the extensions, the whole thing. The wrapper is
the price (see problem 3).

### macOS, x64

Zig cannot link for an Apple target (problem 3), so this one uses Apple's own clang:

```bash
CC_x86_64_apple_darwin="clang -arch x86_64" \
CXX_x86_64_apple_darwin="clang++ -arch x86_64" \
AR_x86_64_apple_darwin="ar" \
  cargo build --release --target x86_64-apple-darwin -p sumimi --bin sumimi
```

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

---

## Unresolved

* **The extensions on Linux** (problem 1) — the blocker. It needs (a) or (b) from
  mneme#422, and (b) is a change to the product.
* **Windows** (problem 5) — not built, not linked, not run.
* **A static musl product** (problem 2) — needs every extension inside the binary, and
  `iceberg` and `httpfs` are not in DuckDB's bundled sources.
* **The symbols** (problem 4) — whether a cross-built artefact should keep its symbol table
  is a choice, not a fact.
* **The release script** — `scripts/release.sh` has a `mac` command; a `linux` one (build
  locally, bundle, upload) does not exist yet, and the container image's Dockerfile still
  compiles from source inside the image.

---

## The links

* **mneme#422** — the measurements, the mechanism, the three ways forward.
* **RELEASE.md** — the release procedure (the traps of a cross-built artefact are listed
  there too).
* `scripts/zig-macos-linker.py` — the linker wrapper.
* `service/examples/parquet_probe.rs` — the probe.
