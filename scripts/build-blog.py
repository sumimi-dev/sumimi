#!/usr/bin/env python3
"""Build the blog's pages from their Markdown.

The pages are written in Markdown (`docs/blog/<slug>/index.md` and
`docs/zh/blog/<slug>/index.md`) and rendered into HTML **at the same path**
(`docs/blog/<slug>/index.html`) ⇒ ⇒ ⇒ so every URL that ever existed keeps
working ⇒ ⇒ ⇒ ⇒.

The chrome — the header, the footer, the site's own head — is in
`scripts/blog-chrome.html` ⇒ ⇒ ⇒ one file to touch when the site changes
its look ⇒ ⇒ ⇒ ⇒.

Usage:

    python3 scripts/build-blog.py              # every page
    python3 scripts/build-blog.py the-linux-floor   # one page, both languages
"""

import html
import json
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import icons  # noqa: E402
from mdtext import is_cjk, join, protect, restore, visible  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
CHROME = (ROOT / "scripts" / "blog-chrome.html").read_text(encoding="utf-8")

# **The site's own words** ⇒ ⇒ ⇒ — the chrome is one file, but the two
# languages say different things in it ⇒ ⇒ ⇒ ⇒.
WORDS = {
    "en": {
        "SKIP": "Skip to content",
        "NAV_ARIA": "Main",
        "HOME": "Home",
        "DOCS": "Docs",
        "BLOG": "Blog",
        "LICENCE": "Apache-2.0 licensed. Self-hosted, cookieless, no telemetry.",
        "LANG_LABEL": "中文",
        "LANG_ARIA": "Switch to 中文",
        "LANG_HREFLANG": "zh-Hans",
        "HTML_LANG": "en",
        "OG_LOCALE": "en_US",
        "IN_LANGUAGE": "en",
        "ROOT": "../../",
        "RAIL_TITLE": "Blog",
        "RAIL_ARIA": "Blog",
        "RAIL_GROUP": "%s",
        "RAIL_TITLE_DOCS": "Documentation",
        "RAIL_ARIA_DOCS": "Documentation",
        "RAIL_TITLE_STORAGE": "Storage",
        "RAIL_ARIA_STORAGE": "Storage",
        "OG_LOCALE_OTHER": "zh_CN",
        "CRUMB": {"Documentation": "文档", "Storage": "存储", "Blog": "博客"},
        "READ": "min read",
    },
    "zh": {
        "SKIP": "跳到正文",
        "NAV_ARIA": "主导航",
        "HOME": "首页",
        "DOCS": "文档",
        "BLOG": "博客",
        "LICENCE": "Apache-2.0 许可。自托管、无 cookie、无遥测。",
        "LANG_LABEL": "English",
        "LANG_ARIA": "Switch to English",
        "LANG_HREFLANG": "en",
        "HTML_LANG": "zh-CN",
        "OG_LOCALE": "zh_CN",
        "IN_LANGUAGE": "zh-CN",
        "ROOT": "../../../",
        "RAIL_TITLE": "博客",
        "RAIL_ARIA": "博客",
        "RAIL_GROUP": "%s",
        "RAIL_TITLE_DOCS": "文档",
        "RAIL_ARIA_DOCS": "文档",
        "RAIL_TITLE_STORAGE": "存储",
        "RAIL_ARIA_STORAGE": "存储",
        "OG_LOCALE_OTHER": "en_US",
        "CRUMB": {"Documentation": "文档", "Storage": "存储", "Blog": "博客"},
        "READ": "分钟",
    },
}




def front_matter(text):
    """The `---` block at the top — the keys and the values."""
    if not text.startswith("---\n"):
        return {}, text
    end = text.index("\n---\n", 3)
    block = text[4:end]
    rest = text[end + 5:]
    out = {}
    key = None
    for line in block.split("\n"):
        if not line.strip():
            continue
        if line.startswith(" "):
            # **A continuation** ⇒ ⇒ ⇒ — the value runs over several lines ⇒
            # ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            if key:
                out[key] = join([out[key], line])
            continue
        key, _, value = line.partition(":")
        key = key.strip()
        out[key] = value.strip().strip('"')
    return out, rest


def inline(text):
    """The inline markup — code, bold, italic, links."""
    out = html.escape(text, quote=False)
    out = re.sub(r"`([^`]+)`", r"<code>\1</code>", out)
    out = re.sub(
        r"\*\*(.+?)\*\*",
        lambda m: "<strong>%s</strong>"
        % re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", m.group(1)),
        out,
    )
    out = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", out)
    out = re.sub(
        r"\[([^\]]+)\]\(([^)]+)\)",
        lambda m: '<a href="%s">%s</a>' % (m.group(2), m.group(1)),
        out,
    )
    return out


def attribute(value):
    """A value that goes into an attribute — the quotes are escaped."""
    return html.escape(value, quote=True).replace("'", "&#x27;")


def dedent(lines):
    """The code's own indentation — the HTML does not carry it."""
    widths = [len(line) - len(line.lstrip()) for line in lines if line.strip()]
    cut = min(widths) if widths else 0
    return [line[cut:] if line.strip() else "" for line in lines]


# **The two rules for a heading's id** ⇒ ⇒ ⇒ — the articles collapse the
# spaces, the hand-written pages did not ⇒ ⇒ ⇒ ⇒ ⇒. The links between the
# pages were written by hand, so their rule must not change ⇒ ⇒ ⇒ ⇒ ⇒.
COLLAPSE_SLUGS = True


def heading(text):
    """A heading — its text and its id (`{#the-id}` at the end, if it has one)."""
    match = re.match(r"^(.*?)\s*\{#([^}]+)\}\s*$", text)
    if match:
        return match.group(1).strip(), match.group(2).strip()
    return text, slug(text)


def slug(text):
    """A heading's id — the way GitHub makes one."""
    out = re.sub(r"[^\w\s-]", "", text.lower())
    if COLLAPSE_SLUGS:
        return re.sub(r"\s+", "-", out.strip())
    return re.sub(r"\s", "-", out.strip())


def render(lines):
    """The Markdown — as HTML. The subset the articles use."""
    out = []
    index = 0
    while index < len(lines):
        line = lines[index]
        index += 1
        if not line.strip():
            continue
        if line.strip() == "---":
            # **The footnote** ⇒ ⇒ ⇒ — it is rendered under the article ⇒ ⇒ ⇒.
            break
        # **a code block**
        if line.strip().startswith("```"):
            language = line.strip()[3:].strip()
            block = []
            while index < len(lines) and not lines[index].strip().startswith("```"):
                block.append(lines[index])
                index += 1
            index += 1
            out.append(
                '<pre class="shell"><code>%s</code></pre>'
                % code_body(dedent(block))
            )
            continue
        # **a table**
        if line.startswith("|") and index < len(lines) and set(
            lines[index].replace("|", "").strip()
        ) <= set("- :"):
            head = [cell.strip() for cell in line.strip().strip("|").split("|")]
            index += 1
            rows = []
            while index < len(lines) and lines[index].startswith("|"):
                rows.append(
                    [cell.strip() for cell in lines[index].strip().strip("|").split("|")]
                )
                index += 1
            cells = "".join("<th>%s</th>" % inline(cell) for cell in head)
            body_rows = ""
            for row in rows:
                body_rows += "<tr>%s</tr>" % "".join(
                    "<td>%s</td>" % inline(cell) for cell in row
                )
            out.append(
                '<div class="table-wrap">\n<table>\n<thead>\n<tr>%s</tr>\n</thead>\n'
                "<tbody>\n%s</tbody>\n</table>\n</div>" % (cells, body_rows)
            )
            continue
        # **a list**
        if re.match(r"^\s*([-*] |\d+\. )", line):
            block = [line]
            while index < len(lines):
                nxt = lines[index]
                if not nxt.strip():
                    # **A blank line** ⇒ ⇒ ⇒ — the list goes on if the next
                    # line is still one of its items ⇒ ⇒ ⇒ ⇒.
                    look = index + 1
                    while look < len(lines) and not lines[look].strip():
                        look += 1
                    if look < len(lines) and re.match(
                        r"^\s*([-*] |\d+\. )", lines[look]
                    ):
                        block.append("")
                        index += 1
                        continue
                    break
                if re.match(r"^\s*([-*] |\d+\. )", nxt) or nxt.startswith("  "):
                    block.append(nxt)
                    index += 1
                    continue
                break
            out.append(list_html(block))
            continue
        # **a callout** — a quote
        if line.startswith("> "):
            block = [line[2:] if len(line) > 1 else ""]
            while index < len(lines) and (
                lines[index].startswith("> ") or lines[index].strip() == ">"
            ):
                block.append(lines[index][2:] if len(lines[index]) > 1 else "")
                index += 1
            out.append(callout_html(block))
            continue
        # **a directive** — a block the Markdown gives a name
        if line.startswith("::: "):
            name = line[4:].strip().split(" ", 1)[0]
            if name in ("card-grid", "post-list"):
                # **The cards that follow** — they go into one list.
                style = "grid" if name == "card-grid" else "list"
                classes = line[4:].strip()[len(name):].strip()
                cards = []
                while index < len(lines) and not lines[index].strip():
                    index += 1
                while index < len(lines) and lines[index].startswith("::: card "):
                    head = lines[index][4:].strip()
                    card = []
                    index += 1
                    while index < len(lines) and lines[index].strip() != ":::":
                        card.append(lines[index])
                        index += 1
                    index += 1
                    cards.append(
                        directive_html("card " + style + head[len(style):], card)
                    )
                out.append(
                    '<ul class="%s">\n%s\n</ul>'
                    % (classes or name, "\n".join(cards))
                )
                continue
            block = []
            if name != "meta":
                # **The meta line** — it has no body of its own.
                while index < len(lines) and lines[index].strip() != ":::":
                    block.append(lines[index])
                    index += 1
                index += 1
            out.append(directive_html(line[4:].strip(), block))
            continue
        # **a heading**
        if line.startswith("## "):
            title, ident = heading(line[3:].strip())
            out.append('<h2 id="%s">%s</h2>' % (ident, inline(title)))
            continue
        if line.startswith("### "):
            title, ident = heading(line[4:].strip())
            out.append('<h3 id="%s">%s</h3>' % (ident, inline(title)))
            continue
        if line.startswith("#### "):
            title, ident = heading(line[5:].strip())
            out.append('<h4 id="%s">%s</h4>' % (ident, inline(title)))
            continue
        # **a paragraph** — the lines until the next block
        para = [line.strip()]
        while index < len(lines) and lines[index].strip() and not re.match(
            r"^(```|\||[-*] |\d+\. |#{2,4} |>|---$|:{3} )", lines[index]
        ):
            para.append(lines[index].strip())
            index += 1
        protected, store = protect("\n".join(para))
        out.append("<p>\n%s\n</p>" % inline(restore(join(protected.split("\n")), store)))
    return "\n".join(out)


# **The icon in a callout's title** —— the same one the hand-written pages
# had ⇒ ⇒ ⇒ so the box looks the same ⇒ ⇒ ⇒ ⇒.
CALLOUT_ICON = (
    '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"'
    ' aria-hidden="true"><path d="M12 3v12"/><path d="M7 10l5 5 5-5"/>'
    '<path d="M4 21h16"/></svg>'
)


def callout_html(block):
    """A quote — as the callout box the site already has."""
    paragraphs = []
    current = []
    code = None
    for line in block:
        stripped = line.strip()
        if stripped.startswith("```"):
            if code is None:
                code = []
                continue
            paragraphs.append(("code", code))
            code = None
            continue
        if code is not None:
            code.append(stripped)
            continue
        if stripped:
            current.append(stripped)
        elif current:
            paragraphs.append(" ".join(current))
            current = []
    if current:
        paragraphs.append(" ".join(current))
    if code is not None:
        paragraphs.append(("code", code))
    if not paragraphs:
        return ""
    out = ['<div class="callout tip">']
    first = paragraphs[0]
    title = first[0] if isinstance(first, tuple) else first
    out.append(
        '<p class="callout-title">%s%s</p>' % (CALLOUT_ICON, inline(title))
    )
    for paragraph in paragraphs[1:]:
        if isinstance(paragraph, tuple):
            out.append(
                '<pre class="shell"><code>%s</code></pre>' % code_body(paragraph[1])
            )
        else:
            out.append("<p>\n%s\n</p>" % inline(paragraph))
    out.append("</div>")
    return "\n".join(out)


def list_html(block):
    """A list — with its nesting and its numbers."""
    items = []
    current = None
    for line in block:
        match = re.match(r"^(\s*)([-*] |(\d+)\. )(.*)$", line)
        if match:
            indent = len(match.group(1))
            ordered = match.group(3) is not None
            if current is None or indent <= current["indent"]:
                current = {
                    "indent": indent,
                    "ordered": ordered,
                    "text": [match.group(4)],
                    "body": [],
                }
                items.append(current)
            else:
                # **A nested item** ⇒ ⇒ ⇒ — it belongs to the item above it
                # ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                current["body"].append(line[current["indent"] + 2 :])
            continue
        if current is None:
            continue
        stripped = line.strip()
        if not stripped:
            current["body"].append("")
            continue
        lead = len(line) - len(line.lstrip())
        if lead <= current["indent"] + 2:
            # **The item's own paragraph goes on** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            current["text"].append(stripped)
        else:
            current["body"].append(line[current["indent"] + 2 :])
    html_items = []
    for item in items:
        text = join(item["text"])
        body = (
            render(item["body"])
            if any(entry.strip() for entry in item["body"])
            else ""
        )
        if body:
            html_items.append("<li>%s\n%s\n</li>" % (inline(text), body))
        else:
            html_items.append("<li>%s</li>" % inline(text))
    tag = "ol" if items and items[0]["ordered"] else "ul"
    return "<%s>\n%s\n</%s>" % (tag, "\n".join(html_items), tag)


# **The posts, in the order the rail lists them** ⇒ ⇒ ⇒ — grouped by what
# they are about ⇒ ⇒ ⇒ ⇒ ⇒.
GROUPS = [
    (["the-retrospective", "why-duckdb", "how-much-traffic"]),
    ([
        "the-sort-key",
        "where-the-properties-live",
        "duckdb-compression",
        "version-by-version",
        "after-the-migration",
        "leaving-umami",
    ]),
    (["duckdb-vs-postgresql", "why-four-backends", "sumimi-lite"]),
    (["the-linux-floor", "the-macos-floor"]),
]

# **The groups, in the two languages** ⇒ ⇒ ⇒ — the rail reads the reader's
# language ⇒ ⇒ ⇒ ⇒ ⇒.
GROUP_NAMES = {
    "en": ["Start here", "Storage", "Engines and backends", "The floors"],
    "zh": ["从这里开始", "存储", "引擎与后端", "两条底线"],
}


def rail(language, slug, prefix="../"):
    """The left rail — the posts, grouped, the current one marked."""
    folder = ROOT / ("docs/zh/blog" if language == "zh" else "docs/blog")
    labels = {}
    for markdown in folder.glob("*/index.md"):
        meta, _ = front_matter(markdown.read_text(encoding="utf-8"))
        labels[markdown.parent.name] = meta.get("nav", meta.get("title", ""))
    words = WORDS[language]
    out = ['<aside class="docs-rail">']
    out.append('<p class="rail-title">%s</p>' % words["RAIL_TITLE"])
    out.append('<nav class="rail-nav" aria-label="%s">' % words["RAIL_ARIA"])
    names = GROUP_NAMES[language]
    for index, slugs in enumerate(GROUPS):
        out.append('<p class="rail-group">%s</p>' % names[index])
        for one in slugs:
            if one not in labels:
                continue
            current = ' aria-current="page"' if one == slug else ""
            out.append(
                '<a href="%s%s/"%s>%s</a>' % (prefix, one, current, labels[one])
            )
    out.append("</nav>")
    out.append("</aside>")
    return "\n".join(out)


def page(meta, body, language, slug, date_label):
    """One page — the chrome plus the article."""
    main, _, footnote = body.partition("\n---\n")
    body = render(main.split("\n"))
    words = WORDS[language]
    canonical = "https://sumimi.dev/%sblog/%s/" % (
        "zh/" if language == "zh" else "",
        slug,
    )
    other = "https://sumimi.dev/%sblog/%s/" % (
        "" if language == "zh" else "zh/",
        slug,
    )
    title = meta["title"]
    description = meta["description"]
    lede = meta.get("lede", "")
    date = meta.get("date", "")

    structured = {
        "@context": "https://schema.org",
        "@type": "BlogPosting",
        "headline": title,
        "description": description,
        "url": canonical,
        "mainEntityOfPage": {"@type": "WebPage", "@id": canonical},
        "datePublished": date,
        "dateModified": date,
        "inLanguage": words["IN_LANGUAGE"],
        "image": "https://sumimi.dev/assets/og.png",
        "author": {"@type": "Organization", "name": "Sumimi 数咪咪"},
        "publisher": {
            "@type": "Organization",
            "name": "Sumimi 数咪咪",
            "logo": {"@type": "ImageObject", "url": "https://sumimi.dev/assets/og.png"},
        },
    }
    crumbs = {
        "@context": "https://schema.org",
        "@type": "BreadcrumbList",
        "itemListElement": [
            {
                "@type": "ListItem",
                "position": 1,
                "name": "Home" if language == "en" else "首页",
                "item": "https://sumimi.dev/%s" % ("zh/" if language == "zh" else ""),
            },
            {
                "@type": "ListItem",
                "position": 2,
                "name": "Blog" if language == "en" else "博客",
                "item": "https://sumimi.dev/%sblog/" % ("zh/" if language == "zh" else ""),
            },
            {"@type": "ListItem", "position": 3, "name": title, "item": canonical},
        ],
    }

    head = (
        "<title>%s</title>\n"
        '<meta name="description" content="%s">\n'
        '<link rel="canonical" href="%s">\n'
        '<meta property="og:type" content="article">\n'
        '<meta property="og:site_name" content="Sumimi 数咪咪">\n'
        '<meta property="og:title" content="%s">\n'
        '<meta property="og:description" content="%s">\n'
        '<meta property="og:url" content="%s">\n'
        '<meta property="og:image" content="https://sumimi.dev/assets/og.png">\n'
        '<meta property="og:image:width" content="1200">\n'
        '<meta property="og:image:height" content="630">\n'
        '<meta property="og:image:alt" content="Sumimi — self-hosted web analytics for a cheap VPS">\n'
        '<meta property="article:published_time" content="%s">\n'
        '<meta property="article:author" content="Sumimi 数咪咪">\n'
        '<meta property="article:publisher" content="Sumimi 数咪咪">\n'
        '<meta property="og:locale" content="%s">\n'
        '<meta name="twitter:card" content="summary_large_image">\n'
        '<meta name="twitter:title" content="%s">\n'
        '<meta name="twitter:description" content="%s">\n'
        '<meta name="twitter:image" content="https://sumimi.dev/assets/og.png">\n'
        '<script type="application/ld+json">%s</script>\n'
        '<script type="application/ld+json">%s</script>\n'
        '<link rel="alternate" hreflang="en" href="%s">\n'
        '<link rel="alternate" hreflang="zh-CN" href="%s">\n'
        '<link rel="alternate" hreflang="x-default" href="%s">\n'
        % (
            attribute(title),
            attribute(description),
            canonical,
            attribute(title),
            attribute(description),
            canonical,
            date,
            words["OG_LOCALE"],
            attribute(title),
            attribute(description),
            json.dumps(structured, ensure_ascii=False),
            json.dumps(crumbs, ensure_ascii=False),
            other if language == "zh" else canonical,
            canonical if language == "zh" else other,
            other if language == "zh" else canonical,
        )
    )

    article = (
        '<div class="post-head">\n'
        '      <p class="post-meta"><time datetime="%s">%s</time><span>%s</span></p>\n'
        '      <h1 class="page-title">%s</h1>\n'
        '      <p class="page-lede">\n%s\n      </p>\n'
        "    </div>\n\n"
        '    <article class="post-body">\n%s\n    </article>\n'
        % (
            date,
            date_label,
            meta.get("read", words["READ"]),
            attribute(title),
            inline(lede),
            body,
        )
    )
    if footnote:
        article += '\n    <p class="footnote">\n%s\n    </p>\n' % inline(
            join(footnote.split("\n"))
        )

    chrome = CHROME.replace("{{HEAD_META}}", head)
    chrome = chrome.replace("{{ARTICLE}}", article)
    chrome = chrome.replace("{{RAIL}}", rail(language, slug))
    # **The other language** ⇒ ⇒ ⇒ — a relative path ⇒ ⇒ ⇒ ⇒ so the site
    # works under a sub-path too ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    sibling = "%s%sblog/%s/" % (
        words["ROOT"],
        "zh/" if language == "en" else "",
        slug,
    )
    chrome = chrome.replace("{{LANG_HREF}}", sibling)
    chrome = chrome.replace("{{LANG_HREFLANG}}", words["LANG_HREFLANG"])
    chrome = chrome.replace("{{LANG_ARIA}}", words["LANG_ARIA"])
    chrome = chrome.replace("{{LANG_LABEL}}", words["LANG_LABEL"])
    chrome = chrome.replace("{{HTML_LANG}}", words["HTML_LANG"])
    chrome = chrome.replace("{{ROOT}}", words["ROOT"])
    chrome = chrome.replace("{{ASSETS}}", words["ROOT"])
    chrome = chrome.replace("{{CURRENT_DOCS}}", "")
    chrome = chrome.replace("{{CURRENT_BLOG}}", ' aria-current="page"')
    for key in ("SKIP", "NAV_ARIA", "HOME", "DOCS", "BLOG", "LICENCE"):
        chrome = chrome.replace("{{%s}}" % key, words[key])
    return chrome


def main() -> int:
    wanted = sys.argv[1:]
    built = 0
    for language, folder in (("en", "blog"), ("zh", "zh/blog")):
        base = ROOT / "docs" / folder
        for markdown in sorted(base.glob("*/index.md")):
            slug = markdown.parent.name
            if wanted and slug not in wanted:
                continue
            meta, body = front_matter(markdown.read_text(encoding="utf-8"))
            date_label = meta.get("date_label", meta.get("date", ""))
            rendered = page(meta, body, language, slug, date_label)
            target = markdown.with_name("index.html")
            target.write_text(rendered, encoding="utf-8")
            built += 1
            print("  %s" % target.relative_to(ROOT))
    print("%d page(s) built" % built)
    return 0



def code_body(lines):
    """A code block — the comment lines in the class the pages already used."""
    out = []
    for line in lines:
        escaped = html.escape(line, quote=False)
        if line.lstrip().startswith("#"):
            pad = line[: len(line) - len(line.lstrip())]
            out.append(
                '%s<span class="cmt">%s</span>'
                % (html.escape(pad, quote=False), escaped[len(pad):])
            )
        else:
            out.append(escaped)
    return "\n".join(out)


def directive_html(head, block):
    """A `::: name` block — the parts the plain Markdown cannot say.

    **endpoint** — one HTTP endpoint, as the card the API page draws.
    **card** — one tile in a grid: the icon, the title, the text.
    **lede** — a paragraph that introduces a section.
    **html** — a piece of markup the Markdown has no word for.
    """
    name = head.split(" ", 1)[0].strip()
    argument = head[len(name):].strip()
    body = render(block)
    if name == "endpoint":
        method, _, path = argument.partition(" ")
        return (
            '<details class="endpoint">\n'
            '<summary><span class="method %s">%s</span> '
            '<span class="endpoint-path">%s</span></summary>\n'
            '<div class="endpoint-body">\n%s\n</div>\n</details>'
            % (method.lower(), inline(method), inline(path), body)
        )
    if name == "card":
        style, _, argument = argument.partition(" ")
        icon, _, title = argument.partition("|")
        if style == "list":
            # **The date and the reading time** — the post-list shows them
            # above the title.
            level = "h3"
            if " " in icon:
                level, _, icon = icon.partition(" ")
            meta = ""
            if body.startswith("<p class=\"post-meta\">"):
                cut = body.index("</p>") + 4
                meta, body = body[:cut], body[cut:].lstrip()
            return (
                '<li class="post-item">\n%s\n<%s>%s</%s>\n%s\n</li>'
                % (meta, level, inline(title.strip()), level, body)
            )
        return (
            "<li>\n"
            '<div class="card-title">\n%s\n<h3>%s</h3>\n</div>\n%s\n</li>'
            % (icons.icon(icon.strip()), inline(title.strip()), body)
        )
    if name == "meta":
        pieces = argument.split("|")
        date = pieces[0].strip() if pieces else ""
        label = pieces[1].strip() if len(pieces) > 1 else ""
        read = pieces[2].strip() if len(pieces) > 2 else ""
        return (
            '<p class="post-meta"><time datetime="%s">%s</time><span>%s</span></p>'
            % (attribute(date), inline(label), inline(read))
        )
    if name == "lede":
        return '<p class="lede">\n%s\n</p>' % body
    if name == "html":
        return body
    raise ValueError("unknown directive: %s" % name)


if __name__ == "__main__":
    raise SystemExit(main())
