#!/usr/bin/env python3
"""**Turn the debugger's numbers into names** — an MSVC map file knows which
symbol an address belongs to, and a debugger without a PDB only knows the
number.

    python3 scripts/exp-resolve.py <map file> <cdb output>

It prints the address, the symbol the map file has for it, and how far into
that symbol it is. The addresses the debugger prints are relative to the
module's load address, and the map file says what that is.
"""

import bisect
import re
import sys


def load_map(path):
    base = 0
    symbols = []
    in_publics = False
    with open(path, errors="replace") as handle:
        for line in handle:
            found = re.search(r"Preferred load address is ([0-9a-fA-F]+)", line)
            if found:
                base = int(found.group(1), 16)
            # **The header of the table** — MSVC writes
            # `Address  Publics by Value  RVA+Base`, so the name is in the line
            # and not at its start.
            if "Publics by Value" in line or "Static symbols" in line:
                in_publics = True
                continue
            if not in_publics:
                continue
            found = re.match(
                r"\s*([0-9a-fA-F]{4}):([0-9a-fA-F]{8})\s+(\S+)\s+([0-9a-fA-F]{8,16})",
                line,
            )
            if found:
                symbols.append((int(found.group(4), 16), found.group(3)))
    symbols.sort()
    return base, symbols


def resolve(rva, base, symbols):
    va = base + rva
    index = bisect.bisect_right(symbols, (va, "￿")) - 1
    if index < 0:
        return f"{va:#x} <nothing below it>"
    symbol_va, name = symbols[index]
    return f"{name}+{va - symbol_va:#x}"


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    base, symbols = load_map(sys.argv[1])
    print(f"the map file has {len(symbols)} symbols, load address {base:#x}")
    for va, name in symbols[:5]:
        print(f"  the first symbol: {va:#x} {name}")
    seen = []
    with open(sys.argv[2], errors="replace") as handle:
        for line in handle:
            for found in re.finditer(r"rip=([0-9a-fA-F`]+)", line):
                raw = found.group(1).replace("`", "")
                seen.append(("rip", int(raw, 16) - base))
            # **A stack line** — `module+0x1234` when there is no symbol.
            for found in re.finditer(r"([A-Za-z0-9_.\-]+)\+0x([0-9a-fA-F]+)", line):
                seen.append((f"stack {found.group(1)}", int(found.group(2), 16)))
    if not seen:
        print("no addresses in the debugger's output")
        return 0
    for kind, rva in seen:
        if rva < 0:
            print(f"{kind:28} {rva:#x} (outside the image)")
            continue
        print(f"{kind:28} rva={rva:#010x}  {resolve(rva, base, symbols)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
