#!/usr/bin/env python3
"""The text rules the blog's Markdown and HTML share.

Two things about a line of text are the same in both directions ⇒ ⇒ ⇒ — how
a Chinese character is measured (it is two columns) ⇒ ⇒ ⇒ ⇒, and where a
line may be broken (not inside a link, not inside a code span) ⇒ ⇒ ⇒ ⇒ ⇒.

So they live here, and both `build-blog.py` and `html2md.py` use them ⇒ ⇒ ⇒.
"""

import re
import unicodedata

# **The width of a line** ⇒ ⇒ ⇒ — in display columns ⇒ ⇒ ⇒ ⇒ (a Chinese
# character is two) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so an English line is about 78 and a
# Chinese one about 39 characters ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
WIDTH = 78

# **The two things that must not be broken across lines.**
LINK = re.compile(r"\[([^\]]+)\]\(([^)\s]+)\)")
CODE = re.compile(r"`([^`]+)`")


def is_cjk(char):
    """A character that takes two columns — and no space around it."""
    return unicodedata.east_asian_width(char) in "WF"


def columns(text):
    """The width of a string — in display columns."""
    return sum(2 if is_cjk(char) else 1 for char in text)


def visible(text):
    """The characters of a string that are text — the markers are not."""
    return text.strip(" *`[]()")


# **The punctuation that hugs its neighbour** ⇒ ⇒ ⇒ — no space around it ⇒
# ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
HUG = set("（），、。；：！？「」【】《》～")


def needs_space(before, after):
    """Whether two words are separated by a space ⇒ ⇒ ⇒.

    A Chinese sentence has no spaces in it ⇒ ⇒ ⇒ ⇒, but a Chinese word and a
    Latin one do ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and the punctuation hugs whatever is next
    to it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    """
    if before in HUG or after in HUG:
        return False
    if is_cjk(before) and is_cjk(after):
        return False
    return True


def join(parts):
    """The lines of one piece of text — joined the way the language wants.

    A space goes between a Chinese word and a Latin one ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ and
    between two Latin words ⇒ ⇒ ⇒ ⇒ ⇒ ⇒; it does not go inside a Chinese
    sentence ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    """
    if isinstance(parts, str):
        parts = parts.split("\n")
    out = ""
    for part in parts:
        part = part.strip()
        if not part:
            continue
        if not out:
            out = part
            continue
        before = visible(out)[-1] if visible(out) else ""
        after = visible(part)[:1]
        if before == "—":
            # **An em dash** ⇒ ⇒ ⇒ — the house style puts a space after it
            # ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            out += " " + part
        elif before and after and needs_space(before, after):
            out += " " + part
        else:
            out += part
    return out


def protect(text):
    """The links and the code spans — they are put aside, so that a line
    break cannot land inside one ⇒ ⇒ ⇒."""
    store = []

    def keep(match):
        store.append(match.group(0))
        return "\x00%d\x00" % (len(store) - 1)

    text = LINK.sub(keep, text)
    text = CODE.sub(keep, text)
    text = re.sub(r"\*\*", keep, text)
    return text, store


def restore(text, store):
    """The links and the code spans — put back."""
    return re.sub(r"\x00(\d+)\x00", lambda m: store[int(m.group(1))], text)


def space_cjk(text):
    """The space between a Chinese word and a Latin one ⇒ ⇒ ⇒.

    The Chinese pages put one space there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — the whole site
    does ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and the punctuation hugs its neighbour ⇒ ⇒ ⇒
    ⇒ ⇒ ⇒.
    """
    text = re.sub(r"([\u4e00-\u9fff])([A-Za-z0-9\x00`\[\(])", r"\1 \2", text)
    text = re.sub(r"([A-Za-z0-9\x00`\]\)])([\u4e00-\u9fff])", r"\1 \2", text)
    text = re.sub(r"([（），。；：！？、「」【】])\s+", r"\1", text)
    text = re.sub(r"(?<=\S)\s+([），。；：！？、「」【】])", r"\1", text)
    return text


# **The pieces that are one word** ⇒ ⇒ ⇒ — a code span, a bold run ⇒ ⇒ ⇒
# ⇒ ⇒ ⇒ ⇒. A space goes outside them, never inside ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
ATOM = re.compile(r"`[^`]*`|\*\*[^*]+\*\*")


def space_markdown(text):
    """The space between a Chinese word and a Latin one, in Markdown.

    A code span and a bold run are one word ⇒ ⇒ ⇒ — the space goes next to
    them, not inside them ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    """
    out = []
    pos = 0
    for match in ATOM.finditer(text):
        out.append(space_cjk(text[pos : match.start()]))
        atom = match.group(0)
        content = atom[2:-2] if atom.startswith("**") else atom[1:-1]
        before = text[match.start() - 1] if match.start() else ""
        after = text[match.end()] if match.end() < len(text) else ""
        first = content[0] if content else ""
        last = content[-1] if content else ""
        latin_first = first.isascii() and first.isalnum()
        latin_last = last.isascii() and last.isalnum()
        prefix = (
            " " if before and before not in HUG and is_cjk(before) and latin_first else ""
        )
        suffix = (
            " " if after and after not in HUG and is_cjk(after) and latin_last else ""
        )
        out.append(prefix + atom + suffix)
        pos = match.end()
    out.append(space_cjk(text[pos:]))
    return "".join(out)


def wrap(text, width=WIDTH):
    """The text — folded into lines of that width."""
    lines = []
    for paragraph in text.split("\n"):
        current = ""
        current_width = 0
        index = 0
        length = len(paragraph)
        while index < length:
            char = paragraph[index]
            if char == " ":
                if current:
                    current += " "
                    current_width += 1
                index += 1
                continue
            if is_cjk(char):
                token = char
                index += 1
            else:
                end = index
                while end < length and paragraph[end] != " " and not is_cjk(paragraph[end]):
                    end += 1
                token = paragraph[index:end]
                index = end
            token_width = columns(token)
            if current_width + token_width > width and current.strip():
                lines.append(current.rstrip())
                current = ""
                current_width = 0
            current += token
            current_width += token_width
        lines.append(current.rstrip())
    return "\n".join(lines)
