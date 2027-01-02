#!/usr/bin/env python3
"""Build the documentation pages from their Markdown.

The blog's articles are written in Markdown (`scripts/build-blog.py`); the
pages around them — the install guide, the CLI, the HTTP API, the storage
section — are written in Markdown too, here. The HTML lands **at the same
path** (`docs/<page>/index.html`), so every URL keeps working.

The chrome is the same file the blog uses (`scripts/blog-chrome.html`), with
two differences: the left rail is the one for this section, and the root
prefix is however deep the page sits.

Usage:

    python3 scripts/build-pages.py            # every page, both languages
    python3 scripts/build-pages.py install    # one page, both languages
"""

import html
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

# **The blog's builder** ⇒ ⇒ ⇒ — the file has a dash in its name ⇒ ⇒ ⇒ ⇒ so it
# is loaded by hand ⇒ ⇒ ⇒ ⇒ ⇒.
import importlib.util  # noqa: E402

_spec = importlib.util.spec_from_file_location(
    "build_blog", str(pathlib.Path(__file__).resolve().parent / "build-blog.py")
)
build_blog = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(build_blog)

# **The pages' own rule for a heading's id** ⇒ ⇒ ⇒ — the links between the
# hand-written pages were written with it ⇒ ⇒ ⇒ ⇒ ⇒.
build_blog.COLLAPSE_SLUGS = False

CHROME = build_blog.CHROME
ROOT = build_blog.ROOT
WORDS = build_blog.WORDS
attribute = build_blog.attribute
front_matter = build_blog.front_matter
inline = build_blog.inline
join = build_blog.join
render = build_blog.render

# **Where each section lives** ⇒ ⇒ ⇒ — the breadcrumb's middle item ⇒ ⇒ ⇒ ⇒.
SECTION_URL = {
    "Documentation": "docs/",
    "Storage": "storage/",
    "Blog": "blog/",
}

# **The pages and the rail each one shows** ⇒ ⇒ ⇒ — the rail is the site's
# own table of contents ⇒ ⇒ ⇒ ⇒.
DOC_RAIL = {
    "en": [
        ("Overview", ["docs"]),
        ("Getting started", ["install", "self-host"]),
        ("Using it", ["tracker", "api", "cli"]),
        ("Telemetry", ["telemetry"]),
        ("Reference", ["memory", "privacy", "faq"]),
    ],
    "zh": [
        ("概览", ["docs"]),
        ("上手", ["install", "self-host"]),
        ("使用", ["tracker", "api", "cli"]),
        ("遥测", ["telemetry"]),
        ("参考", ["memory", "privacy", "faq"]),
    ],
}

# **The rail of the storage section** ⇒ ⇒ ⇒ — one group, the six pieces ⇒ ⇒ ⇒.
STORAGE_RAIL = {
    "en": ("The six principles", [
        "append-only-is-the-dividend",
        "order-is-the-lever",
        "parquet-ifies-the-storage",
        "the-shape-is-written-once",
        "the-storage-does-not-bend",
        "the-unit-is-the-lever",
    ]),
    "zh": ("六条原则", [
        "append-only-is-the-dividend",
        "order-is-the-lever",
        "parquet-ifies-the-storage",
        "the-shape-is-written-once",
        "the-storage-does-not-bend",
        "the-unit-is-the-lever",
    ]),
}

# **The pages** ⇒ ⇒ ⇒ — the path, the rail they show and where they sit in
# the breadcrumb ⇒ ⇒ ⇒ ⇒.
# **The pages the build owns** ⇒ ⇒ ⇒ — the front door (`docs/index.html`)
# and the 404 stay hand-written ⇒ ⇒ ⇒ ⇒ ⇒.
PAGES = [
    ("docs", "docs", "Documentation", "docs", "../"),
    ("install", "docs", "Documentation", "docs", "../"),
    ("self-host", "docs", "Documentation", "docs", "../"),
    ("tracker", "docs", "Documentation", "docs", "../"),
    ("api", "docs", "Documentation", "docs", "../"),
    ("cli", "docs", "Documentation", "docs", "../"),
    ("memory", "docs", "Documentation", "docs", "../"),
    ("privacy", "docs", "Documentation", "docs", "../"),
    ("faq", "docs", "Documentation", "docs", "../"),
    ("telemetry", "docs", "Documentation", "docs", "../"),
    ("storage", "storage", "Storage", "post", ""),
    ("storage/append-only-is-the-dividend", "storage", "Storage", "post", "../"),
    ("storage/order-is-the-lever", "storage", "Storage", "post", "../"),
    ("storage/parquet-ifies-the-storage", "storage", "Storage", "post", "../"),
    ("storage/the-shape-is-written-once", "storage", "Storage", "post", "../"),
    ("storage/the-storage-does-not-bend", "storage", "Storage", "post", "../"),
    ("storage/the-unit-is-the-lever", "storage", "Storage", "post", "../"),
    ("blog", "blog", "Blog", "post", ""),
]


def labels_for(folder):
    """The rail label of every page in a folder — from their front matter."""
    labels = {}
    for markdown in folder.glob("*/index.md"):
        meta, _ = front_matter(markdown.read_text(encoding="utf-8"))
        labels[markdown.parent.name] = meta.get("nav", meta.get("title", ""))
    return labels


def rail(kind, language, path, prefix):
    """The left rail — the pages of this section, the current one marked."""
    if kind == "none":
        return ""
    words = WORDS[language]
    out = ['<aside class="docs-rail">']
    if kind == "docs":
        base = ROOT / ("docs/zh" if language == "zh" else "docs")
        labels = labels_for(base)
        out.append('<p class="rail-title">%s</p>' % words["RAIL_TITLE_DOCS"])
        out.append('<nav class="rail-nav" aria-label="%s">' % words["RAIL_ARIA_DOCS"])
        for group, pages in DOC_RAIL[language]:
            out.append('<p class="rail-group">%s</p>' % group)
            for one in pages:
                current = ' aria-current="page"' if one == path.split("/")[-1] else ""
                out.append(
                    '<a href="%s%s/"%s>%s</a>'
                    % (prefix, one, current, labels.get(one, one))
                )
        out.append("</nav>")
        out.append("</aside>")
        return "\n".join(out)
    if kind == "storage":
        base = ROOT / ("docs/zh/storage" if language == "zh" else "docs/storage")
        labels = labels_for(base)
        group, pages = STORAGE_RAIL[language]
        out.append('<p class="rail-title">%s</p>' % words["RAIL_TITLE_STORAGE"])
        out.append('<nav class="rail-nav" aria-label="%s">' % words["RAIL_ARIA_STORAGE"])
        out.append('<p class="rail-group">%s</p>' % group)
        for one in pages:
            current = ' aria-current="page"' if one == path.split("/")[-1] else ""
            out.append(
                '<a href="%s%s/"%s>%s</a>' % (prefix, one, current, labels.get(one, one))
            )
        out.append("</nav>")
        out.append("</aside>")
        return "\n".join(out)
    return build_blog.rail(language, path, prefix)


def page(meta, body, language, path, kind, crumb, shape="docs", rail_prefix="../"):
    """One documentation page — the chrome plus the body."""
    main, _, footnote = body.partition("\n---\n")
    rendered = render(main.split("\n"))
    words = WORDS[language]
    # **How deep this page sits** ⇒ ⇒ ⇒ — the root is how many levels up the
    # site is ⇒ ⇒ ⇒ ⇒.
    depth = len([p for p in path.split("/") if p])
    # **Two prefixes** ⇒ ⇒ ⇒ — the home is this language's home, the assets
    # are the site's ⇒ ⇒ ⇒ ⇒.
    prefix = "../" * depth
    assets = "../" * (depth + (1 if language == "zh" else 0))
    if not prefix:
        prefix = "./"
    base = "https://sumimi.dev/%s%s/" % ("zh/" if language == "zh" else "", path)
    other = "https://sumimi.dev/%s%s/" % (
        "" if language == "zh" else "zh/",
        path,
    )
    title = meta["title"]
    description = meta["description"]
    lede = meta.get("lede", "")

    json_kind = meta.get("json_type", "TechArticle")
    # **A blog is named; an article has a headline** ⇒ ⇒ ⇒ — schema.org is
    # fussy about that ⇒ ⇒ ⇒ ⇒.
    structured = {
        "@context": "https://schema.org",
        "@type": json_kind,
        "description": description,
        "url": base,
        "inLanguage": words["IN_LANGUAGE"],
        "image": "https://sumimi.dev/assets/og.png",
        "author": {"@type": "Organization", "name": "Sumimi 数咪咪"},
        "isPartOf": {
            "@type": "WebSite",
            "name": "Sumimi",
            "url": "https://sumimi.dev/",
        },
    }
    if json_kind == "Blog":
        structured["name"] = meta.get("json_name", title)
    else:
        structured["headline"] = title
    if crumb:
        items = [
            {
                "@type": "ListItem",
                "position": 1,
                "name": "Home" if language == "en" else "首页",
                "item": "https://sumimi.dev/%s" % ("zh/" if language == "zh" else ""),
            },
            {
                "@type": "ListItem",
                "position": 2,
                "name": crumb if language == "en" else words["CRUMB"][crumb],
                "item": "https://sumimi.dev/%s%s"
                % ("zh/" if language == "zh" else "", SECTION_URL[crumb]),
            },
        ]
        if path not in ("", "docs", "blog", "storage"):
            items.append(
                {"@type": "ListItem", "position": 3, "name": title, "item": base}
            )
        crumbs = {
            "@context": "https://schema.org",
            "@type": "BreadcrumbList",
            "itemListElement": items,
        }
        crumb_json = (
            '<script type="application/ld+json">%s</script>'
            % json.dumps(crumbs, ensure_ascii=False)
        )
    else:
        crumb_json = ""

    og_description = description
    english = "https://sumimi.dev/%s/" % path
    head = "\n".join(
        [
            "<title>%s</title>" % attribute(title),
            '<meta name="description" content="%s">' % attribute(description),
            '<link rel="canonical" href="%s">' % base,
            '<meta property="og:type" content="%s">'
            % meta.get("og_type", "article"),
            '<meta property="og:site_name" content="Sumimi 数咪咪">',
            '<meta property="og:title" content="%s">' % attribute(title),
            '<meta property="og:description" content="%s">' % attribute(og_description),
            '<meta property="og:url" content="%s">' % base,
            '<meta property="og:image" content="https://sumimi.dev/assets/og.png">',
            '<meta property="og:image:width" content="1200">',
            '<meta property="og:image:height" content="630">',
            '<meta property="og:image:alt" content="Sumimi — self-hosted web analytics for a cheap VPS">',
            '<meta property="og:locale" content="%s">' % words["OG_LOCALE"],
            '<meta property="og:locale:alternate" content="%s">'
            % words["OG_LOCALE_OTHER"],
            '<meta name="twitter:card" content="summary_large_image">',
            '<meta name="twitter:title" content="%s">' % attribute(title),
            '<meta name="twitter:description" content="%s">' % attribute(og_description),
            '<meta name="twitter:image" content="https://sumimi.dev/assets/og.png">',
            '<script type="application/ld+json">%s</script>'
            % json.dumps(structured, ensure_ascii=False),
            crumb_json,
            '<link rel="alternate" hreflang="en" href="%s">'
            % (other if language == "zh" else base),
            '<link rel="alternate" hreflang="zh-CN" href="%s">'
            % (base if language == "zh" else other),
            '<link rel="alternate" hreflang="x-default" href="%s">' % english,
        ]
    )

    heading = inline(meta.get("heading", title))
    klass = meta.get("article", "docs-body" if shape == "docs" else "post-body")
    if klass == "docs-body":
        article = (
            '<article class="docs-body">\n'
            '    <h1 class="page-title">%s</h1>\n'
            '    <p class="page-lede">\n%s\n    </p>\n\n'
            '    %s\n'
            '    </article>\n'
            % (heading, inline(lede), rendered)
        )
    elif klass and klass != "none":
        article = (
            '    <h1 class="page-title">%s</h1>\n'
            '    <p class="page-lede">\n%s\n    </p>\n\n'
            '    <article class="%s">\n%s\n    </article>\n'
            % (heading, inline(lede), klass, rendered)
        )
    else:
        article = (
            '    <h1 class="page-title">%s</h1>\n'
            '    <p class="page-lede">\n%s\n    </p>\n\n'
            '    %s\n'
            % (heading, inline(lede), rendered)
        )
    if footnote:
        article += '\n    <p class="footnote">\n%s\n    </p>\n' % inline(
            join(footnote.split("\n"))
        )

    chrome = CHROME
    chrome = chrome.replace("{{HEAD_META}}", head)
    chrome = chrome.replace("{{RAIL}}", rail(kind, language, path, rail_prefix))
    chrome = chrome.replace("{{ARTICLE}}", article)
    sibling = "../" * depth + ("zh/" if language == "en" else "") + path + "/"
    chrome = chrome.replace("{{LANG_HREF}}", sibling)
    chrome = chrome.replace("{{LANG_HREFLANG}}", words["LANG_HREFLANG"])
    chrome = chrome.replace("{{LANG_ARIA}}", words["LANG_ARIA"])
    chrome = chrome.replace("{{LANG_LABEL}}", words["LANG_LABEL"])
    chrome = chrome.replace("{{HTML_LANG}}", words["HTML_LANG"])
    chrome = chrome.replace("{{ROOT}}", prefix)
    chrome = chrome.replace("{{ASSETS}}", assets)
    section = meta.get("section", "Docs")
    chrome = chrome.replace(
        "{{CURRENT_DOCS}}", ' aria-current="page"' if section == "Docs" else ""
    )
    chrome = chrome.replace(
        "{{CURRENT_BLOG}}", ' aria-current="page"' if section == "Blog" else ""
    )
    for key in ("SKIP", "NAV_ARIA", "HOME", "DOCS", "BLOG", "LICENCE"):
        chrome = chrome.replace("{{%s}}" % key, words[key])
    return chrome


def main() -> int:
    wanted = sys.argv[1:]
    built = 0
    for language, folder in (("en", "docs"), ("zh", "docs/zh")):
        for path, kind, crumb, shape, rail_prefix in PAGES:
            if wanted and path not in wanted:
                continue
            markdown = ROOT / folder / path / "index.md" if path else ROOT / folder / "index.md"
            if not markdown.exists():
                continue
            meta, body = front_matter(markdown.read_text(encoding="utf-8"))
            rendered = page(meta, body, language, path, kind, crumb, shape, rail_prefix)
            target = markdown.with_name("index.html")
            target.write_text(rendered, encoding="utf-8")
            built += 1
            print("  %s" % target.relative_to(ROOT))
    print("%d page(s) built" % built)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
