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


def join(parts):
    """The lines of one piece of text — joined the way the language wants.

    A space goes between two words of the Latin kind ⇒ ⇒ ⇒ and nowhere else
    ⇒ ⇒ ⇒ ⇒ — a Chinese sentence does not have spaces in it ⇒ ⇒ ⇒ ⇒ ⇒.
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
        elif before and after and not is_cjk(before) and not is_cjk(after):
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
    return text, store


def restore(text, store):
    """The links and the code spans — put back."""
    return re.sub(r"\x00(\d+)\x00", lambda m: store[int(m.group(1))], text)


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
