---
title: Your program won't start on Debian 11 — the engine was compiled against a newer glibc, and that one lacks the symbols
description: A binary that links a prebuilt C++ engine inherits the glibc that engine was built on. Our Linux binaries need glibc 2.38, so Debian 11, Debian 12 and Ubuntu 22.04 refuse to start them — the container is unaffected, because a container brings its own glibc. Here are the two commands that tells you whether your own binary is affected, what the floor costs you, and the three ways out.'
date: 2027-01-01
date_label: 1 January 2027
read: 9 min read
lede: **On Debian 11 a program can fail before it starts, and the error names a symbol, not the line you got
        wrong.** We found the cause, measured the floor, and give you the two commands that decide whether your own
        binary is affected — and the one thing to install before you run them.
---

- **Who is affected:** anyone who downloads one of our Linux binaries — the `x86_64` or
  the `aarch64` — and runs it on a host whose C library is older than glibc 2.38. That is Debian 11
  and 12, Ubuntu 18.04, 20.04 and 22.04, RHEL 8 and 9, and CentOS 7. **Alpine is a different
  failure**: there is no glibc at all, so the loader is missing and the error is
  `not found`, not a version.
- **Who is not affected:** the container image, the macOS and Windows builds, and any Linux host
  from 2024 on: Ubuntu 24.04, Debian 13, Fedora 39 and newer.
- **Where it stands:** the cause is confirmed and the floor is measured. **The fix is not
  decided yet** — the three ways out and what each of them costs are below. Whatever we decide, the
  floor goes into the [install page](../../docs/install/), so the next release says it out loud.

## One command reproduces it: what a program that will not start looks like

We publish a built DuckDB engine to save compilation time: the C++ build is
**91–95% of the whole build** — 2 minutes 24 seconds on a 16-core Mac, 11.5 to 20.8 minutes per
target in CI. The package carries the engine archive and the link instructions, and a downstream developer
links it as written.

Take the Linux build we ship, put it on a Debian 11 box, and run it. **Install the two packages
first** — a bare Debian 11 has neither the decompressor nor the binary reader:

```bash
apt-get install -y xz-utils binutils
version=sumimi-v0.25.0-Linux-x86_64
curl -sLO https://github.com/sumimi-dev/sumimi/releases/download/v0.25.0/$version.tar.xz
tar xJf $version.tar.xz && ./sumimi --version
```

It did not start. The loader said:

```text
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `GLIBCXX_3.4.29' not found (required by ./sumimi)
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `GLIBCXX_3.4.30' not found (required by ./sumimi)
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `CXXABI_1.3.13' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.32' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: weak version `GLIBC_2.39' not found (required by ./sumimi)
```

On Debian 12 — glibc 2.36 — the C++ lines go away and one line is left:

```text
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by ./sumimi)
```

**Nothing here is about your code.** The program never reached its first instruction: the dynamic
loader could not find four symbols it was linked against. Both architectures behaved the same way — the
`aarch64` build wants the same versions of the same libraries.

**When you see a `version `GLIBC_2.3x' not found` before your program prints anything, look at
what the binary was linked against, not at what your code does.**

## Two floors: the C runtime and the C++ runtime

The error names two libraries, and they have two different floors. Asking the binary itself is the whole
check — one command, no guesswork:

```bash
objdump -T ./sumimi | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1
objdump -T ./sumimi | grep -oE 'GLIBCXX_[0-9.]+|CXXABI_[0-9.]+' | sort -u -V | tail -3
```

Our Linux binaries answer:

```text
GLIBC_2.39
GLIBCXX_3.4.30
CXXABI_1.3.13
```

| library | what it is | what our binaries need | what Debian 11 has | what Debian 12 has |
| --- | --- | --- | --- | --- |
| `libc` | the C runtime — every program links it | **glibc 2.38** (and 2.39 weakly) | 2.31 | 2.36 |
| `libstdc++` | the C++ runtime — DuckDB is C++ | **GLIBCXX_3.4.30** (GCC 12) and CXXABI_1.3.13 | GLIBCXX_3.4.28 (GCC 9) | GLIBCXX_3.4.30 (GCC 12) |

⇒ ⇒ **⇒ ⇒ The real floor is not one number** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ it is the pair** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
**⇒ glibc 2.38 or newer, and a C++ runtime from GCC 12 or newer** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
**⇒ ⇒ which means Debian 12 — released in 2023 — still does not qualify** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
**⇒ ⇒ ⇒ and Debian 13 (2025) and Ubuntu 24.04 (2024) do** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

That is the whole story of a self-hosted product in one line: **the newest servers we support are
younger than the distributions most self-hosters still run.**

## Why: the engine we link was built on a newer system

The prebuilt engine is compiled on the CI runners, and those runners are newer than the boxes people run
servers on. Link a static archive into a program and you inherit its requirements, exactly as you would inherit
a header file's version.

The symptom is invisible until it is fatal: `ldd` on a machine with the right libraries shows
nothing unusual, the build succeeds, the tests pass, and the binary is uploaded. The requirement only shows up
on a host that lacks the symbols, and there it is not a warning — it is the loader refusing to start.

The same mechanism bit us on the other side of the tree, and it is written up in
[the macOS floor](../../blog/the-macos-floor/): on macOS the engine borrows the host's C++ runtime,
and macOS 15's does not have the symbols the engine wants. There the fix was to carry the runtime inside the
binary. **On Linux the equivalent is to compile the engine against the oldest system you support** —
which is the third way out, below.

## The container is not affected, and that is not an accident

The container image compiles the engine **inside the image**, on Debian bookworm — so the binary it
carries asks for glibc 2.34 and nothing newer (bookworm itself provides 2.36), and it carries no
`__isoc23_*` symbol at all:

```bash
docker create --name sumimi ghcr.io/sumimi-dev/sumimi:0.25.0
docker cp sumimi:/app/sumimi ./sumimi-in-image
objdump -T ./sumimi-in-image | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1
# GLIBC_2.34
```

And the container does not care how old the host is: it brings its own C library and its own C++ runtime with
it. **A container on a Debian 11 host runs the same binary that refuses to run on Debian 11.**

That is the practical answer for the boxes we cannot reach: **the container is the portable
form**, and the single file is the fast one. We tried to make the image use the prebuilt engine as well
— it would have cut the image build from 25 minutes to 3 — and it does not link, for exactly the reason this
article is about: the prebuilt wants glibc 2.38 and the image's base is 2.36.

## What the three ways out cost

The floor is a decision about who we support, and it is not a technical question alone. Three ways out, with
what each one costs:

| way | what it does | what it costs |
| --- | --- | --- |
| **A · document the floor** | Say it in the install page: the Linux binaries need glibc 2.38 and a GCC 12 C++ runtime. Old boxes use
            the container. | Nothing to build. The old boxes need Docker. |
| **B · compile the engine in the Linux builds too** | Build the amalgamation on the oldest supported base image, the way the container does. The floor moves
            down to wherever that base image sits. | Each Linux target's build gets about 20 minutes longer, and the build needs the oldest base image
            around. |
| **C · publish an older-glibc engine** | Layer 0 publishes a second package, compiled on an old base image, and the Linux builds link
            that. | Work in layer 0, and a package to keep publishing. |

**Two of the three are about the same thing**: the floor is set by the system the engine was
compiled on, and nothing else moves it. A is free and leaves the old boxes to Docker; B and C buy the single
file back for them, at the price of a slower build or a second package.

## Two commands tell you whether your binary is affected

**The check takes one command, and it is the same one for the C runtime and the C++
runtime.**

Before you ship a binary that links a prebuilt engine, ask it what it needs — on the machine that will run
it, and on the oldest one you support:

```bash
# what the binary needs, hard requirement only
objdump -T ./your-binary | grep ' DF ' | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1

# the C++ runtime it needs
objdump -T ./your-binary | grep -oE 'GLIBCXX_[0-9.]+|CXXABI_[0-9.]+' | sort -u -V | tail -1

# what this machine has
ldd --version | head -1
```

Compare the first number with the last one: if the binary needs a **hard** glibc the machine does
not have, it will not start here. The `grep ' DF '` matters — a weak reference
(`w` in the listing) is a preference, not a requirement, and a binary may carry both.

The C++ runtime is a second floor with its own version number, and it is the one people forget: a machine can
have glibc 2.38 and still be missing `GLIBCXX_3.4.30`.

The same check, on the box itself, is `readelf --version-info ./your-binary | grep GLIBC_ | sort -V |
tail -1`, and for the C++ runtime `strings ./your-binary | grep -oE 'GLIBCXX_[0-9.]+' | sort -V |
tail -1` — the second one is the check people forget, because the C++ symbols are a separate floor with
their own version number.

## Do this now: two ways, no need to wait

If you run servers on an older distribution, you have two moves today, and neither of them waits for us:

- **Run the container** — it carries its own C library and its own C++ runtime, so the age of the
  host stops mattering:
  docker run -d --name sumimi \\
  --restart unless-stopped \\
  -p 3000:3000 -p 443:443 \\
  -v sumimi-data:/data \\
  ghcr.io/sumimi-dev/sumimi:latest
  The image is published for `linux/amd64` and `linux/arm64` under the same tag, and
  it is checked on every release: it is pulled, started, logged into, given a site and an event, and asked
  for its numbers. The administrator's password is printed in the container's log — `docker logs
  sumimi` — because a fresh instance has to have one.
- **Build from source on that machine** — the default build compiles the engine where you build,
  so the binary inherits *your* system's libraries:
  git clone https://github.com/sumimi-dev/sumimi
  cd sumimi && cargo build --release
  # the binary is at target/release/sumimi
  It takes about twenty minutes on a small box — the C++ engine is 91–95% of the build — and the result runs
  on that box and on anything older than it.
  If you are writing your own program against the engine rather than running ours, the same floor is a
  feature:
  # Cargo.toml
  duckdb = { package = "duckdbx", version = "0.1", features = ["bundled"] }

And if you keep the prebuilt engine: **build on the oldest system you support**, not the newest
one you have. The requirement is set where the engine was compiled, and no amount of testing on a modern
machine will find it.

---

**About this article.** Every number was measured on the artefacts and the image of the v0.25.0
      release: the Linux binaries were downloaded from the release page, the failures were reproduced on Debian 11
      (glibc 2.31) and Debian 12 (glibc 2.36) containers, and the requirements were read out of the binaries with
      `objdump -T`. The tracking issue is
      [mneme #531](https://github.com/sumimi-dev/mneme/issues/531); the engine package is
      [sumimi-dev/duckdbx](https://github.com/sumimi-dev/duckdbx), and the macOS story is
      [the macOS floor](../../blog/the-macos-floor/). Third-party names are referenced nominatively.
