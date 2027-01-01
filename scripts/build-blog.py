#!/usr/bin/env python3
"""Build the blog's pages from their Markdown.

The pages are written in Markdown (`docs/blog/<slug>/index.md` and
`docs/zh/blog/<slug>/index.md`) and rendered into HTML **at the same path**
(`docs/blog/<slug>/index.html`) ⇒ ⇒ ⇒ so every URL that ever existed keeps
working ⇒ ⇒ ⇒ ⇒.

The chrome — the header, the footer, the site's own head — is in
`scripts/blog-chrome.html` ⇒ ⇒ ⇒ one file to touch when the site changes
its look ⇒ ⇒ ⇒.

Usage:

    python3 scripts/build-blog.py              # every page
    python3 scripts/build-blog.py the-linux-floor   # one page, both languages
"""

import html
import json
import pathlib
import re
import sys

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
        "OG_LOCALE": "en_US",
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
        "OG_LOCALE": "zh_CN",
        "READ": "约 9 分钟",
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
                out[key] = (out[key] + " " + line.strip()).strip()
            continue
        key, _, value = line.partition(":")
        key = key.strip()
        out[key] = value.strip().strip('"')
    return out, rest


def inline(text):
    """The inline markup — code, bold, italic, links."""
    out = html.escape(text, quote=False)
    out = re.sub(r"`([^`]+)`", r"<code>\1</code>", out)
    out = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", out)
    out = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", out)
    out = re.sub(
        r"\[([^\]]+)\]\(([^)]+)\)",
        lambda m: '<a href="%s">%s</a>' % (m.group(2), m.group(1)),
        out,
    )
    return out


def render(body):
    """The Markdown → HTML — the subset the articles use."""
    out = []
    lines = body.split("\n")
    index = 0
    while index < len(lines):
        line = lines[index]
        index += 1
        if not line.strip():
            continue
        # **a code block**
        if line.startswith("```"):
            language = line[3:].strip()
            block = []
            while index < len(lines) and not lines[index].startswith("```"):
                block.append(lines[index])
                index += 1
            index += 1
            out.append(
                '<pre><code class="language-%s">%s</code></pre>'
                % (language, html.escape("\n".join(block), quote=False))
            )
            continue
        # **a table**
        if line.startswith("|") and index < len(lines) and set(lines[index].replace("|", "").strip()) <= set("- :"):
            head = [cell.strip() for cell in line.strip().strip("|").split("|")]
            index += 1
            rows = []
            while index < len(lines) and lines[index].startswith("|"):
                rows.append([cell.strip() for cell in lines[index].strip().strip("|").split("|")])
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
        if line.startswith("- ") or line.startswith("* "):
            items = []
            item = [line[2:].strip()]
            index += 1
            while index < len(lines):
                nxt = lines[index]
                if nxt.startswith("- ") or nxt.startswith("* "):
                    # **The next item** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
                    items.append(" ".join(item))
                    item = [nxt[2:].strip()]
                    index += 1
                    continue
                if nxt.startswith("  ") and nxt.strip():
                    # **The item runs over several lines** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
                    item.append(nxt.strip())
                    index += 1
                    continue
                break
            items.append(" ".join(item))
            out.append(
                "<ul>\n%s\n</ul>"
                % "\n".join("  <li>%s</li>" % inline(item) for item in items)
            )
            continue
        # **a heading**
        if line.startswith("## "):
            out.append("<h2>%s</h2>" % inline(line[3:].strip()))
            continue
        if line.startswith("### "):
            out.append("<h3>%s</h3>" % inline(line[4:].strip()))
            continue
        # **a paragraph** — the lines until the next block
        para = [line.strip()]
        while index < len(lines) and lines[index].strip() and not re.match(
            r"^(```|\||[-*] |#|---$)", lines[index]
        ):
            para.append(lines[index].strip())
            index += 1
        out.append("<p>\n%s\n</p>" % inline(" ".join(para)))
    return "\n".join(out)


def page(meta, body, language, slug, date_label):
    """One page — the chrome plus the article."""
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
    footnote = meta.get("footnote", "")

    structured = {
        "@context": "https://schema.org",
        "@type": "BlogPosting",
        "headline": title,
        "description": description,
        "url": canonical,
        "mainEntityOfPage": {"@type": "WebPage", "@id": canonical},
        "datePublished": meta.get("date", ""),
        "dateModified": meta.get("date", ""),
        "inLanguage": "zh-CN",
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
            {"@type": "ListItem", "position": 1, "name": "Home" if language == "en" else "首页",
             "item": "https://sumimi.dev/%s" % ("zh/" if language == "zh" else "")},
            {"@type": "ListItem", "position": 2, "name": "Blog" if language == "en" else "博客",
             "item": "https://sumimi.dev/%sblog/" % ("zh/" if language == "zh" else "")},
            {"@type": "ListItem", "position": 3, "name": title, "item": canonical},
        ],
    }

    head = (
        '<title>%s</title>\n'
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
            title, description, canonical,
            title, description, canonical,
            meta.get("date", ""), words["OG_LOCALE"],
            title, description,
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
            meta.get("date", ""),
            date_label,
            meta.get("read", words["READ"]),
            title,
            inline(lede),

            body,
        )
    )
    if footnote:
        article += '\n    <p class="footnote">\n%s\n    </p>\n' % inline(footnote)

    chrome = CHROME.replace("{{HEAD_META}}", head)
    chrome = chrome.replace("{{ARTICLE}}", article)
    chrome = chrome.replace("{{LANG_HREF}}", other if language == "en" else canonical)
    chrome = chrome.replace("{{LANG_HREFLANG}}", words["LANG_HREFLANG"])
    chrome = chrome.replace("{{LANG_ARIA}}", words["LANG_ARIA"])
    chrome = chrome.replace("{{LANG_LABEL}}", words["LANG_LABEL"])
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
            rendered = page(meta, render(body), language, slug, date_label)
            target = markdown.with_name("index.html")
            target.write_text(rendered, encoding="utf-8")
            built += 1
            print("  %s" % target.relative_to(ROOT))
    print("%d page(s) built" % built)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
