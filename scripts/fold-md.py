"""Fold the paragraphs of a Markdown article, the way the converter does.

**Why it is a script and not part of the build:** the pages are written in
Markdown and rendered by `scripts/build-blog.py`; this one is the other
direction of the same rules — it re-folds a page after an edit, so that the
line breaks in the source match what the renderer will produce.

    python3 scripts/fold-md.py docs/blog/<slug>/index.md
"""
import pathlib, re, sys
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from mdtext import join, protect, restore, wrap


def fold_block(lines):
    """One block of text — folded."""
    protected, store = protect("\n".join(lines))
    text = restore(join(protected.split("\n")), store).strip()
    if not text:
        return lines
    protected, store = protect(text)
    return [restore(line, store) for line in wrap(protected).split("\n")]


def fold(text):
    # **The front matter** ⇒ ⇒ ⇒ — it is the metadata ⇒ ⇒ ⇒ ⇒ and it stays
    # as it is ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    head = ""
    if text.startswith("---\n"):
        end = text.index("\n---\n", 3)
        head, text = text[: end + 5], text[end + 5 :]
    # **The footnote** ⇒ ⇒ ⇒ — it is one line, and it stays one line ⇒ ⇒ ⇒
    # ⇒ ⇒ ⇒.
    foot = ""
    if "\n---\n" in text:
        cut = text.rindex("\n---\n")
        foot, text = text[cut:], text[:cut]
    return head + fold_body(text) + foot


def fold_body(text):
    lines = text.split("\n")
    out = []
    index = 0
    in_code = False
    while index < len(lines):
        line = lines[index]
        if line.strip().startswith("```"):
            in_code = not in_code
            out.append(line)
            index += 1
            continue
        if in_code:
            out.append(line)
            index += 1
            continue
        if not line.strip():
            out.append(line)
            index += 1
            continue
        if line.startswith(("|", ">", "#", "---")):
            out.append(line)
            index += 1
            continue
        if line.startswith(":::"):
            # **A directive** — its own block, folded as a body ⇒ ⇒ ⇒.
            out.append(line)
            index += 1
            inner = []
            while index < len(lines) and lines[index].strip() != ":::":
                inner.append(lines[index])
                index += 1
            out.extend(fold_body("\n".join(inner)).split("\n"))
            if index < len(lines):
                out.append(lines[index])
                index += 1
            continue
        match = re.match(r"^(\s*)([-*] |\d+\. )(.*)$", line)
        if match:
            indent, marker, first = match.group(1), match.group(2), match.group(3)
            body = [first]
            index += 1
            while index < len(lines):
                nxt = lines[index]
                if not nxt.strip():
                    # **A blank line** ⇒ ⇒ ⇒ — the item goes on if the next
                    # line is still inside it ⇒ ⇒ ⇒ ⇒.
                    look = index + 1
                    while look < len(lines) and not lines[look].strip():
                        look += 1
                    if look < len(lines) and (
                        lines[look].startswith("  ")
                        or lines[look].strip().startswith("```")
                    ):
                        body.append("")
                        index += 1
                        continue
                    break
                if nxt.startswith("  "):
                    body.append(nxt[2:])
                    index += 1
                    continue
                break
            folded = fold_body("\n".join(body)).split("\n")
            out.append(indent + marker + folded[0])
            for line in folded[1:]:
                out.append(indent + "  " + line if line.strip() else "")
            continue
        block = [line.strip()]
        index += 1
        while index < len(lines) and lines[index].strip() and not lines[index].startswith(
            ("|", ">", "#", "---", ":::")
        ) and not re.match(r"^\s*([-*] |\d+\. )", lines[index]):
            block.append(lines[index].strip())
            index += 1
        out.extend(fold_block(block))
    return "\n".join(out)


if __name__ == "__main__":
    for path in sys.argv[1:]:
        p = pathlib.Path(path)
        text = p.read_text(encoding="utf-8")
        new = fold(text)
        if new != text:
            p.write_text(new, encoding="utf-8")
            print("folded", path)
