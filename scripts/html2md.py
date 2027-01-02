#!/usr/bin/env python3
"""Turn a blog page back into the Markdown it was written in.

The pages are written in Markdown and rendered by `scripts/build-blog.py`.
This is the other direction: it takes an HTML page and gives back the
Markdown, front matter and all ⇒ ⇒ ⇒ so a page that was written by hand can
join the others without being retyped ⇒ ⇒ ⇒ ⇒.

The HTML is **parsed into a tree** (`html.parser`) rather than cut with
regular expressions ⇒ ⇒ ⇒ the old version did that, and it lost three
things that every article has: the ordered lists became unordered ones, the
code blocks inside a list item were flattened into the paragraph, and a
nested list was cut in half ⇒ ⇒ ⇒ ⇒.

Usage:

    python3 scripts/html2md.py docs/blog/the-linux-floor/index.html
    python3 scripts/html2md.py --all      # every page, both languages
"""

import html
import pathlib
import re
import sys
from html.parser import HTMLParser

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import icons  # noqa: E402
from mdtext import (  # noqa: E402
    columns,
    is_cjk,
    join,
    protect,
    restore,
    space_markdown,
    visible,
    wrap,
)

ROOT = pathlib.Path(__file__).resolve().parent.parent

# **The width of a line** ⇒ ⇒ ⇒ — in display columns ⇒ ⇒ ⇒ ⇒ (a Chinese
# character is two) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so an English line is about 78 and a
# Chinese one about 39 characters ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
WIDTH = 78

# **The tags that end a line of text** ⇒ ⇒ ⇒ — the rest are containers.
BLOCK = {"p", "ul", "ol", "pre", "table", "h2", "h3", "h4", "blockquote", "div"}

# **The tags that carry no children.**
VOID = {"br", "img", "hr", "meta", "link", "input", "source", "area", "base", "col"}


class Node:
    """One node of the tree — a tag with attributes and children."""

    def __init__(self, tag, attrs=None):
        self.tag = tag
        self.attrs = dict(attrs or {})
        self.children = []

    def find(self, tag):
        """The first child with that tag."""
        for child in self.children:
            if isinstance(child, Node) and child.tag == tag:
                return child
        return None

    def items(self, tag):
        """The children with that tag."""
        return [c for c in self.children if isinstance(c, Node) and c.tag == tag]


class Builder(HTMLParser):
    """The HTML — as a tree."""

    def __init__(self):
        super().__init__(convert_charrefs=False)
        self.root = Node("#root")
        self.stack = [self.root]

    def handle_starttag(self, tag, attrs):
        node = Node(tag, attrs)
        self.stack[-1].children.append(node)
        if tag not in VOID:
            self.stack.append(node)

    def handle_startendtag(self, tag, attrs):
        self.stack[-1].children.append(Node(tag, attrs))

    def handle_endtag(self, tag):
        for index in range(len(self.stack) - 1, 0, -1):
            if self.stack[index].tag == tag:
                del self.stack[index:]
                return

    def handle_data(self, data):
        self.stack[-1].children.append(data)

    def handle_entityref(self, name):
        self.stack[-1].children.append(html.unescape("&%s;" % name))

    def handle_charref(self, name):
        self.stack[-1].children.append(html.unescape("&#%s;" % name))






def paragraph(text, indent=""):
    """A paragraph — folded, and indented."""
    protected, store = protect(text)
    text = restore(join(protected.split("\n")), store).strip()
    text = space_markdown(text)
    if not text:
        return ""
    protected, store = protect(text)
    lines = [restore(line, store) for line in wrap(protected).split("\n")]
    return "\n".join(indent + line if line.strip() else "" for line in lines)


def descendants(node, tag):
    """Every descendant with that tag — the rows sit under `thead`."""
    out = []
    for child in node.children:
        if isinstance(child, Node):
            if child.tag == tag:
                out.append(child)
            out.extend(descendants(child, tag))
    return out


def text_of(node):
    """The text inside a node — the tags out, the entities in."""
    out = []

    def walk(current):
        for child in current.children:
            if isinstance(child, str):
                out.append(child)
            elif child.tag not in ("script", "style"):
                walk(child)

    walk(node)
    return re.sub(r"\s+", " ", html.unescape("".join(out))).strip()


def inline(node):
    """The inline markup — as Markdown."""
    out = []
    for child in node.children:
        if isinstance(child, str):
            out.append(child)
        else:
            out.append(inline_tag(child))
    return "".join(out)


def inline_tag(node):
    """One inline element — as Markdown."""
    tag = node.tag
    if tag == "code":
        return "`%s`" % text_of(node)
    if tag in ("strong", "b"):
        return "**%s**" % inline(node).strip()
    if tag in ("em", "i"):
        return "*%s*" % inline(node).strip()
    if tag == "a":
        href = node.attrs.get("href", "")
        label = inline(node).strip() or href
        return "[%s](%s)" % (label, href)
    if tag == "br":
        return "\n"
    if tag == "sup":
        return text_of(node).translate(SUPERSCRIPT)
    if tag == "sub":
        return text_of(node).translate(SUBSCRIPT)
    return inline(node)


def code_block(node, indent):
    """A `pre` — as a fenced block, the code verbatim."""
    code = node.find("code")
    body = ""
    language = ""
    if code is not None:
        body = html.unescape(text_of_raw(code))
        found = re.search(r"language-([\w.+-]+)", code.attrs.get("class", ""))
        if found:
            language = found.group(1)
    body = dedent(body)
    return "%s```%s\n%s\n%s```" % (indent, language, body, indent)


def text_of_raw(node):
    """The text of a node — the tags out, the entities in, the spacing kept."""
    out = []

    def walk(current):
        for child in current.children:
            if isinstance(child, str):
                out.append(child)
            elif child.tag not in ("script", "style"):
                walk(child)

    walk(node)
    return html.unescape("".join(out))


def dedent(text):
    """The code's own indentation — the Markdown does not carry it."""
    lines = text.split("\n")
    while lines and not lines[0].strip():
        lines.pop(0)
    while lines and not lines[-1].strip():
        lines.pop()
    widths = [len(line) - len(line.lstrip()) for line in lines if line.strip()]
    cut = min(widths) if widths else 0
    return "\n".join(line[cut:] if line.strip() else "" for line in lines)


def table_block(node, indent):
    """A `table` — as a Markdown table."""
    rows = []
    for row in descendants(node, "tr"):
        cells = []
        for cell in row.children:
            if isinstance(cell, Node) and cell.tag in ("td", "th"):
                cells.append(
                    space_markdown(join(inline(cell)).strip()).replace("|", "\\|")
                )
        if cells:
            rows.append(cells)
    if not rows:
        return ""
    width = max(len(row) for row in rows)
    rows = [row + [""] * (width - len(row)) for row in rows]
    lines = ["| " + " | ".join(rows[0]) + " |"]
    lines.append("|" + "|".join([" --- "] * width) + "|")
    for row in rows[1:]:
        lines.append("| " + " | ".join(row) + " |")
    return "\n".join(indent + line for line in lines)


def split_item(item):
    """A list item — its own text, and the blocks that follow it."""
    head = []
    rest = []
    state = "head"
    tail = []
    for child in item.children:
        if isinstance(child, str):
            if state == "head":
                head.append(child)
            else:
                # **The text after a block** ⇒ ⇒ ⇒ — it is a paragraph of
                # its own ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                tail.append(child)
            continue
        if state == "head" and child.tag not in BLOCK:
            head.append(inline_tag(child))
            continue
        if state == "head" and child.tag == "p":
            # **The item's own paragraph** ⇒ ⇒ ⇒ — it goes on the item's
            # line ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            head.append(inline(child))
        else:
            rest.append(child)
        state = "rest"
    if "".join(tail).strip():
        paragraph_node = Node("p")
        paragraph_node.children.append("".join(tail))
        rest.append(paragraph_node)
    # **The line breaks stay** ⇒ ⇒ ⇒ — the paragraph folds them the way
    # the language wants ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    return "".join(head).strip(), rest


SUPERSCRIPT = str.maketrans("0123456789+-=()n", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿ")
SUBSCRIPT = str.maketrans("0123456789+-=()", "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎")


def card_block(item, indent, style):
    """A card — as the `::: card` the renderer knows.

    **The icon is the SVG the page already drew** ⇒ ⇒ ⇒ — the name comes
    from `icons.py` ⇒ ⇒ ⇒ ⇒.

    **Two kinds** ⇒ ⇒ ⇒ — the tile in a grid (`grid`) and the row in a
    list (`list`) ⇒ ⇒ ⇒ ⇒.
    """
    title_node = item.find("div")
    icon = ""
    heading = ""
    level = "h3"
    if title_node is not None:
        svg = title_node.find("svg")
        if svg is not None:
            icon = icons.name_of(raw_of(svg))
        for child in title_node.children:
            if isinstance(child, Node) and child.tag == "h3":
                heading = join(inline(child)).strip()
    else:
        for child in item.children:
            if isinstance(child, Node) and child.tag in ("h2", "h3"):
                heading = join(inline(child)).strip()
                level = child.tag
                break
    rest = [
        child
        for child in item.children
        if child is not title_node
        and not (
            isinstance(child, Node)
            and child.tag in ("h2", "h3")
            and join(inline(child)).strip() == heading
        )
    ]
    # **The date and the reading time** — the post-list shows them.
    meta = ""
    for child in rest:
        if isinstance(child, Node) and "post-meta" in child.attrs.get("class", ""):
            when = child.find("time")
            date = when.attrs.get("datetime", "") if when else ""
            label = join(inline(when)).strip() if when else ""
            read = join(inline(child.find("span"))).strip() if child.find("span") else ""
            meta = "%s | %s | %s" % (date, label, read)
            rest.remove(child)
            break
    body = "\n\n".join(render_blocks(rest, indent))
    if meta:
        body = "::: meta %s\n\n%s" % (meta, body)
    if style == "list":
        lines = ["%s::: card list %s | %s" % (indent, level, heading)]
    else:
        lines = ["%s::: card %s %s | %s" % (indent, style, icon, heading)]
    for block in body.split("\n\n"):
        lines.append(indent + block if block.strip() else "")
    lines.append(indent + ":::")
    return "\n".join(lines)


def callout_block(node, indent):
    """A callout box —— as a quote, the first line being its title."""
    lines = []
    for child in node.children:
        if not isinstance(child, Node):
            continue
        if child.tag == "p" and "callout-title" in child.attrs.get("class", ""):
            # **The title keeps the emphasis it had** ⇒ ⇒ ⇒ — a bold title
            # comes back as `**…**` ⇒ ⇒ ⇒ ⇒ and a plain one as text ⇒ ⇒ ⇒ ⇒.
            title = inline(child).strip()
            lines.append("> " + title)
            lines.append(">")
        elif child.tag == "p":
            text = join(inline(child)).strip()
            for piece in wrap(text).split("\n"):
                lines.append("> " + piece)
            lines.append(">")
        elif child.tag == "pre":
            lines.append("> ```")
            for piece in text_of_raw(child).split("\n"):
                lines.append("> " + piece)
            lines.append("> ```")
            lines.append(">")
    while lines and lines[-1] == ">":
        lines.pop()
    return "\n".join(indent + line if line.strip() else "" for line in lines)


def endpoint_block(node, indent):
    """An endpoint card — as the `::: endpoint` the renderer knows."""
    summary = node.find("summary")
    method = ""
    path = ""
    for span in summary.items("span") if summary else []:
        label = inline(span).strip()
        if "endpoint-path" in span.attrs.get("class", ""):
            path = label
        else:
            method = label
    body = node.find("div")
    inner = render_blocks(body.children if body else [], indent)
    return "\n".join(
        [
            "%s::: endpoint %s %s" % (indent, method, path),
            "\n\n".join(inner),
            indent + ":::",
        ]
    )


def list_block(node, indent):
    """A `ul` or an `ol` — as a Markdown list, nested lists and all."""
    lines = []
    number = 0
    for item in node.items("li"):
        number += 1
        marker = "%d. " % number if node.tag == "ol" else "- "
        title_div = item.find("div")
        if title_div is not None and "card-title" in title_div.attrs.get("class", ""):
            lines.append(card_block(item, indent, "grid"))
            lines.append("")
            continue
        if "post-item" in item.attrs.get("class", ""):
            lines.append(card_block(item, indent, "list"))
            lines.append("")
            continue
        head, rest = split_item(item)
        body = render_blocks(rest, indent)
        text = paragraph(head, indent + "  ")
        text = text[len(indent) + 2:] if text.startswith(indent + "  ") else text
        lines.append("%s%s%s" % (indent, marker, text))
        if body:
            lines.append("")
            lines.append(indent_text("\n\n".join(body), indent + "  "))
    return "\n".join(lines)


def indent_text(text, indent):
    """The lines of a block — indented, so it stays inside the item."""
    return "\n".join(indent + line if line.strip() else "" for line in text.split("\n"))


def raw_of(node):
    """The markup of a node — for the small shapes (an icon's paths)."""
    out = []
    for child in node.children:
        if not isinstance(child, Node):
            continue
        attrs = "".join(
            ' %s="%s"' % (key, value) for key, value in child.attrs.items()
        )
        out.append("<%s%s/>" % (child.tag, attrs))
    return "".join(out)


def strip_heading(node):
    """The title and the lede — they are the front matter, not the body."""
    kept = []
    for child in node.children:
        if isinstance(child, Node):
            if (
                (child.tag == "h1" and "page-title" in child.attrs.get("class", ""))
                or (child.tag == "p" and "page-lede" in child.attrs.get("class", ""))
            ):
                continue
            strip_heading(child)
        kept.append(child)
    node.children = kept


def heading_id(title):
    """The id a heading would have — the way GitHub makes one."""
    out = re.sub(r"[^\w\s-]", "", title.lower())
    return re.sub(r"\s+", "-", out.strip())


def render_blocks(children, indent=""):
    """The blocks of a node — as Markdown, one chunk per block."""
    out = []
    for child in children:
        if isinstance(child, str):
            text = child.strip()
            if text:
                out.append(indent + text)
            continue
        tag = child.tag
        if tag == "p":
            out.append(paragraph(join(inline(child)), indent))
        elif tag in ("h2", "h3", "h4"):
            title = join(inline(child)).strip()
            # **The id the page already had** ⇒ ⇒ ⇒ — the links between the
            # pages were written by hand ⇒ ⇒ ⇒ ⇒ ⇒.
            ident = child.attrs.get("id", "")
            if ident and ident != heading_id(title):
                title = "%s {#%s}" % (title, ident)
            out.append(indent + "#" * int(tag[1]) + " " + title)
        elif tag == "pre":
            out.append(code_block(child, indent))
        elif tag == "table":
            out.append(table_block(child, indent))
        elif tag in ("ul", "ol"):
            classes = child.attrs.get("class", "")
            if "card-grid" in classes:
                out.append("%s::: card-grid %s" % (indent, classes))
                out.append("")
            elif "post-list" in classes:
                out.append("%s::: post-list" % indent)
                out.append("")
            out.append(list_block(child, indent))
        elif tag == "div" and "callout" in child.attrs.get("class", ""):
            out.append(callout_block(child, indent))
        elif tag == "details" and "endpoint" in child.attrs.get("class", ""):
            out.append(endpoint_block(child, indent))
        elif tag == "br":
            continue
        else:
            out.extend(render_blocks(child.children, indent))
    return out


def convert(path):
    """One page — the Markdown."""
    page = pathlib.Path(path).read_text(encoding="utf-8")
    builder = Builder()
    builder.feed(page)

    def meta(pattern):
        found = re.search(pattern, page, re.S)
        return found.group(1) if found else ""

    out = ["---"]

    def field(key, value):
        """One front-matter field — and the lines it runs over are indented,
        so the parser can tell them from the next field."""
        lines = dedent(value).split("\n")
        out.append("%s: %s" % (key, lines[0]))
        for line in lines[1:]:
            out.append("        " + line)

    title = meta(r"<title>(.*?)</title>")
    description = meta(r'<meta name="description" content="(.*?)">')
    field("title", html.unescape(title).replace('"', "'"))
    field(
        "description",
        html.unescape(description).strip().rstrip("\"'").replace('"', "'"),
    )
    og_description = meta(r'<meta property="og:description" content="(.*?)">')
    if og_description:
        field(
            "og_description",
            html.unescape(og_description).strip().rstrip("\"'").replace('"', "'"),
        )
    og_type = meta(r'<meta property="og:type" content="(.*?)">')
    if og_type:
        field("og_type", og_type.strip())
    # **The kind of thing the page is** — the json-ld says it.
    kind = meta(r'"@type":\s*"([A-Za-z]+)"')
    if kind:
        field("json_type", kind.strip())
    name = meta(r'"name":\s*"((?:[^"\\]|\\.)*)"')
    if name:
        field("json_name", html.unescape(name).replace('"', "'"))
    # **Which part of the site this page is** — the navigation item that is
    # the current one.
    nav = re.search(
        r'<nav class="site-nav".*?</nav>', page, re.S
    )
    if nav:
        current = re.search(
            r'<a href="[^"]*" aria-current="page">(.*?)</a>', nav.group(0), re.S
        )
        if current:
            field("section", inline_of_fragment(current.group(1)))
    field("date", meta(r'<meta property="article:published_time" content="(.*?)">'))
    label = re.search(r'<p class="post-meta"><time[^>]*>(.*?)</time><span>(.*?)</span>', page, re.S)
    if label:
        field("date_label", re.sub(r"\s+", " ", html.unescape(label.group(1))).strip())
        field("read", re.sub(r"\s+", " ", html.unescape(label.group(2))).strip())
    lede = re.search(r'<p class="page-lede">(.*?)</p>', page, re.S)
    if lede:
        field("lede", inline_of_fragment(lede.group(1)))
    heading = re.search(r'<h1 class="page-title">(.*?)</h1>', page, re.S)
    if heading:
        field("heading", inline_of_fragment(heading.group(1)))
    # **The name the left rail gives this page** — the link that is the
    # current one, inside the rail and not in the site's own navigation.
    rail = re.search(r'<aside class="docs-rail">(.*?)</aside>', page, re.S)
    if rail:
        current = re.search(
            r'<a href="[^"]*" aria-current="page">(.*?)</a>', rail.group(1), re.S
        )
        if current:
            field("nav", inline_of_fragment(current.group(1)))
    else:
        # **A page with no rail of its own** — its own name is the title.
        field("nav", html.unescape(title).replace('"', "'"))
    # **The body** — the page's own content, without the rail (the build
    # draws that) and without the title and the lede (they are the front
    # matter).
    main_block = re.search(r"<main.*?</main>", page, re.S)
    inner_html = main_block.group(0) if main_block else page
    inner_html = re.sub(
        r'<aside class="docs-rail">.*?</aside>', "", inner_html, flags=re.S
    )
    article = re.search(
        r'<article class="([^"]*)">(.*?)</article>', inner_html, re.S
    )
    field("article", article.group(1) if article else "none")
    if article:
        inner_html = article.group(2)

    out.append("---")
    out.append("")
    inner = Builder()
    inner.feed(inner_html)
    strip_heading(inner.root)
    body = "\n\n".join(render_blocks(inner.root.children))
    out.append(body)
    out.append("")
    footnote = re.search(r'<p class="footnote">(.*?)</p>', page, re.S)
    if footnote:
        out.append("---")
        out.append("")
        out.append(inline_of_fragment(footnote.group(1)))
        out.append("")
    text = "\n".join(out)
    return re.sub(r"\n{3,}", "\n\n", text).strip() + "\n"


def inline_of_fragment(fragment):
    """A fragment of HTML — as inline Markdown."""
    builder = Builder()
    builder.feed(fragment)
    return inline(builder.root).strip()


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
