# The artefacts, measured

**Every release records three numbers** ⇒ ⇒ — the size, the whole run, and the
two probes ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **so a release that is worse than the last one
is visible in one line** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**How to measure** ⇒ ⇒ ⇒ `scripts/measure-artefact.sh <target> <binary>` ⇒ ⇒
⇒ ⇒ ⇒ ⇒ ⇒ (the probes have to be built for the same target — they live next
to the artefact) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**Where the numbers come from** ⇒ ⇒ — the maintainer's Mac (an M3 Max) ⇒ ⇒ ⇒
⇒ ⇒ ⇒ the x86_64 row runs under Rosetta ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

---

## The ledger

| release | target | toolchain | raw | xz | the whole run | the Parquet probe | the extension probe |
|---|---|---|---|---|---|---|---|
| v0.19.1 | aarch64-apple-darwin | Apple's clang | 84,321,088 B | 16,762,160 B | 74 ms | 306,894 B | ok |
| v0.20.0 | aarch64-apple-darwin | zig | 81,923,040 B | 16,343,044 B | 88 ms | 306,894 B | ok |
| v0.20.0 | x86_64-apple-darwin | zig | 81,856,304 B | 17,692,276 B | 161 ms | 306,894 B | ok |
| v0.22.0 | aarch64-apple-darwin | Apple's clang | 76,002,192 B | 15,285,084 B | — | 306,894 B | ok |
| v0.23.0 | aarch64-apple-darwin | Apple's clang | 85,181,936 B | 19,077,560 B | 61 ms | 306,894 B | ok |
| v0.24.0 | aarch64-apple-darwin | Apple's clang | 85,231,552 B | 19,085,076 B | 61 ms | 306,894 B | ok |
| v0.25.0 | aarch64-apple-darwin | Apple's clang | 85,096,352 B | 19,073,060 B | 61 ms | 306,894 B | ok |
| v0.23.0 | x86_64-apple-darwin | zig | — | 21,484,272 B | — | 306,894 B | ok |
| v0.23.0 | aarch64-unknown-linux-gnu | zig | — | 21,335,136 B | — | 306,894 B | ok |
| v0.23.0 | x86_64-unknown-linux-gnu | zig | — | 23,387,344 B | — | 306,894 B | ok |

**How to read it.**

- **The size**: the raw binary and the same binary through `xz -9` ⇒ ⇒ the
  number a download pays.
- **The whole run**: the probe process, from the spawn to the exit, five runs,
  the median ⇒ ⇒ **this is where zig's ten extra milliseconds show up** ⇒ ⇒
  ⇒ the probe's *own* phases do not (they are inside the process, and the
  dyld startup is before them) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
- **The two probes**: the Parquet one (the statement that dies in a build
  whose C++ half is wrong) and the extension one (the `dlopen` path — Parquet
  is inside the core, so only this one covers it) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**The thresholds** ⇒ ⇒ — a release is looked at when it is

| | |
|---|---|
| bigger than the last one by more than | 5% |
| slower to start by more than | 50 ms |
| a probe fails | once is enough |

⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** (the start is paid once, by a server that runs for
hours ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so it is a budget, not a bug) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

## What the rows say

**The zig build is 2.8% smaller** (81.9 MB against 84.3 MB) ⇒ ⇒ ⇒ its libc++
goes in statically, so the system's `libc++.1.dylib` is not needed, and it has
no symbol table ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**The work is the same speed; the start is ten milliseconds slower** ⇒ ⇒ ⇒ ⇒
⇒ ⇒ **zig's linker records the imports of the code it stripped** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
⇒ ⇒ (91 symbols from CoreFoundation and 268 from Security, where Apple's
build imports 17 and 4) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ dyld binds all of them at load ⇒
⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

**The x86_64 row is under Rosetta** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (everything is slower there) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
