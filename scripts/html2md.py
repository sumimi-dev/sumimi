#!/usr/bin/env python3
"""Turn a blog page back into the Markdown it was written in.

The pages are written in Markdown and rendered by `scripts/build-blog.py`.
This is the other direction: it takes an HTML page and gives back the
Markdown, front matter and all ⇒ ⇒ ⇒ so a page that was written by hand can
join the others without being retyped ⇒ ⇒ ⇒ ⇒.

Usage:

    python3 scripts/html2md.py docs/blog/the-linux-floor/index.html
    python3 scripts/html2md.py --all      # every page, both languages
"""

import html
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def text_of(fragment):
    """The text of an HTML fragment — the tags out, the entities in."""
    fragment = re.sub(r"<[^>]+>", "", fragment)
    fragment = html.unescape(fragment)
    return re.sub(r"\s+", " ", fragment).strip()


def dedent(text):
    """The HTML's own indentation — the Markdown does not carry it."""
    lines = [line.strip() for line in text.split("\n")]
    return "\n".join(line for line in lines if line)


def inline_of(fragment):
    """The inline markup of an HTML fragment — as Markdown."""
    out = re.sub(r"<code>(.*?)</code>", r"`\1`", fragment, flags=re.S)
    out = re.sub(r"<strong>(.*?)</strong>", r"**\1**", out, flags=re.S)
    out = re.sub(r"<em>(.*?)</em>", r"*\1*", out, flags=re.S)
    out = re.sub(
        r'<a href="([^"]+)">(.*?)</a>',
        lambda m: "[%s](%s)" % (re.sub(r"<[^>]+>", "", m.group(2)), m.group(1)),
        out,
        flags=re.S,
    )
    out = re.sub(r"<[^>]+>", "", out)
    return html.unescape(out).strip()


def block_of(fragment, indent=""):
    """One block of HTML — as Markdown."""
    fragment = fragment.strip()
    if not fragment:
        return ""
    if fragment.startswith("<pre"):
        language = re.search(r'class="language-([^"]+)"', fragment)
        code = re.search(r"<code[^>]*>(.*?)</code>", fragment, re.S)
        body = html.unescape(re.sub(r"<[^>]+>", "", code.group(1))) if code else ""
        return "```%s\n%s\n```" % (language.group(1) if language else "", body)
    if fragment.startswith("<table"):
        rows = []
        for row in re.findall(r"<tr>(.*?)</tr>", fragment, re.S):
            cells = re.findall(r"<t[hd][^>]*>(.*?)</t[hd]>", row, re.S)
            rows.append([inline_of(cell) for cell in cells])
        if not rows:
            return ""
        out = []
        head = rows[0]
        out.append("| " + " | ".join(head) + " |")
        out.append("|" + "|".join([" --- "] * len(head)) + "|")
        for row in rows[1:]:
            out.append("| " + " | ".join(row) + " |")
        return "\n".join(out)
    if fragment.startswith("<ul") or fragment.startswith("<ol"):
        items = re.findall(r"<li>(.*?)</li>", fragment, re.S)
        lines = []
        for item in items:
            inner = block_of(item, indent + "  ")
            lines.append("%s- %s" % (indent, inner.replace("\n", "\n" + indent + "  ")))
        return "\n".join(lines)
    if fragment.startswith("<li"):
        # **The item's own text** ⇒ ⇒ ⇒ — the first thing in it, before any
        # nested block ⇒ ⇒ ⇒ ⇒ (an item that opens with a paragraph keeps
        # that paragraph's text)⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        head = re.split(r"<(p|pre|ul|ol|table)\b", fragment, maxsplit=1)[0]
        head = dedent(inline_of(head))
        rest = fragment[len(head) :] if head and fragment.startswith(head) else ""
        rest = fragment[fragment.index(">") + 1 :] if rest == fragment and ">" in fragment else ""
        body = block_of(rest, indent + "  ") if rest.strip() else ""
        if head and body:
            return head + "\n" + body
        return head or body
    if fragment.startswith("<h3"):
        return "### " + inline_of(re.sub(r"<[^>]+>", "", fragment))
    if fragment.startswith("<h2"):
        return "## " + inline_of(re.sub(r"<[^>]+>", "", fragment))
    if fragment.startswith("<p"):
        return dedent(inline_of(re.sub(r"^<p[^>]*>|</p>$", "", fragment.strip())))
    return dedent(inline_of(fragment))


def split_blocks(article):
    """The article's blocks — the paragraphs, the lists, the tables, the code."""
    blocks = []
    index = 0
    while index < len(article):
        match = re.compile(r"<(p|ul|ol|pre|table|h2|h3)\b").search(article, index)
        if not match:
            break
        start = match.start()
        tag = match.group(1)
        if tag == "p":
            end = article.index("</p>", start) + 4
        elif tag in ("ul", "ol"):
            end = article.index("</%s>" % tag, start) + len(tag) + 3
        elif tag == "pre":
            end = article.index("</pre>", start) + 6
        elif tag == "table":
            end = article.index("</table>", start) + 8
        else:
            end = article.index("</%s>" % tag, start) + len(tag) + 3
        blocks.append(article[start:end])
        index = end
    return blocks


def convert(path):
    """One page — the Markdown."""
    page = pathlib.Path(path).read_text(encoding="utf-8")
    title = re.search(r"<title>(.*?)</title>", page, re.S)
    description = re.search(r'<meta name="description" content="(.*?)">', page, re.S)
    canonical = re.search(r'<link rel="canonical" href="(.*?)">', page, re.S)
    date = re.search(r'<meta property="article:published_time" content="(.*?)">', page, re.S)
    lede = re.search(r'<p class="page-lede">(.*?)</p>', page, re.S)
    article = re.search(r'<article class="post-body">(.*?)</article>', page, re.S)
    footnote = re.search(r'<p class="footnote">(.*?)</p>', page, re.S)

    out = ["---"]

    def field(key, value):
        """One front-matter field — and the lines it runs over are indented,
        so the parser can tell them from the next field."""
        lines = dedent(value).split("\n")
        out.append("%s: %s" % (key, lines[0]))
        for line in lines[1:]:
            out.append("        " + line)

    field("title", html.unescape(title.group(1)).replace('"', "'"))
    field("description", html.unescape(description.group(1)).replace('"', "'"))
    field("date", date.group(1))
    label = re.search(r'<p class="post-meta"><time[^>]*>(.*?)</time><span>(.*?)</span>', page, re.S)
    if label:
        field("date_label", text_of(label.group(1)))
        field("read", text_of(label.group(2)))
    field("lede", inline_of(lede.group(1)))
    out.append("---")
    out.append("")
    for block in split_blocks(article.group(1)):
        out.append(block_of(block))
        out.append("")
    if footnote:
        out.append("---")
        out.append("")
        out.append(inline_of(footnote.group(1)))
        out.append("")
    text = "\n".join(out)
    return re.sub(r"\n{3,}", "\n\n", text).strip() + "\n"


def main() -> int:
    if len(sys.argv) > 1 and sys.argv[1] == "--all":
        targets = sorted(ROOT.glob("docs/blog/*/index.html")) + sorted(
            ROOT.glob("docs/zh/blog/*/index.html")
        )
    else:
        targets = [pathlib.Path(a) for a in sys.argv[1:]]
    for target in targets:
        markdown = target.with_name("index.md")
        markdown.write_text(convert(target), encoding="utf-8")
        print("  %s" % markdown)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
