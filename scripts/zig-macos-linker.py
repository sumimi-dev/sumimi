#!/usr/bin/env python3
"""The linker wrapper that lets `cargo zigbuild` link for an Apple target.

**Why this exists.** On an Apple target rustc hands the linker two `-Wl,` flags:

    -Wl,-force_load <archive>      the archive is a separate argument
    -Wl,-dead_strip

Apple's clang understands both. **Zig's driver does not**: it splits a `-Wl,` list on
commas and hands each item to the linker on its own, so `-force_load` arrives without
its parameter ("expected parameter after -force_load"), and with two `-Wl,` flags in
the line the second one's `-dead_strip` is taken for a file name ("unrecognized file
extension"). `-Xlinker` passes an argument straight through, so this wrapper rewrites
the two flags into that form.

**How to use it.**

    CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=scripts/zig-macos-linker.py \\
      cargo zigbuild --release --target aarch64-apple-darwin -p sumimi --bin sumimi

`cargo-zigbuild` honours `CARGO_TARGET_<TRIPLE>_LINKER`, so the wrapper is what the
link step calls.

**The inner wrapper** (the one cargo-zigbuild generates) is found by its name; the path
is printed by the build if it moved.
"""

import glob
import os
import subprocess
import sys

# The wrapper cargo-zigbuild generates for this target. It lives in its cache, and the
# cache is keyed by the toolchain's configuration, so the path is looked up rather than
# written down.
CACHE = os.path.expanduser("~/Library/Caches/cargo-zigbuild")


def inner_wrapper():
    """The newest wrapper cargo-zigbuild generated for this target."""
    found = glob.glob(
        os.path.join(CACHE, "*", "wrappers", "*", "zigcc-aarch64-apple-darwin-*.sh")
    )
    if not found:
        return None
    return max(found, key=os.path.getmtime)


def rewrite(args):
    """The two `-Wl,` flags, in the form zig's driver understands."""
    out = []
    i = 0
    while i < len(args):
        arg = args[i]
        if arg == "-Wl,-force_load" and i + 1 < len(args):
            out += ["-Xlinker", "-force_load", "-Xlinker", args[i + 1]]
            i += 2
            continue
        if arg == "-Wl,-dead_strip":
            out += ["-Xlinker", "-dead_strip"]
            i += 1
            continue
        out.append(arg)
        i += 1
    return out


def main():
    inner = inner_wrapper()
    if inner is None:
        print(
            "no wrapper from cargo-zigbuild was found under "
            f"{CACHE}\nrun a zigbuild once, then try again",
            file=sys.stderr,
        )
        return 1
    return subprocess.run([inner] + rewrite(sys.argv[1:])).returncode


if __name__ == "__main__":
    sys.exit(main())
