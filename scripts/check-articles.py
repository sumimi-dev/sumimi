#!/usr/bin/env python3
"""The article house rules, checked mechanically.

The writing standard for the blog lives in the private repo
(`edwinjhlee/ai` → `skills/tech-writing/`, and the promotion half in
`skills/开门见山-客户价值第一标题无废话文章写法/`).  What it says in words,
this script checks in the files — the mechanical part, so that a person does
not have to.

What it checks, per article:

  · the metadata agrees with itself — `<title>`, `og:title`, `twitter:title`
    and the JSON-LD `headline` are one string, and so are the descriptions
    (this went wrong once: the body changed the title, four copies of it did
    not, and a reader saw two titles)
  · every code block says its language
  · every table sits in a `table-wrap` (the stylesheet scrolls them)
  · the opening paragraph states the four things: the finding, who is
    affected, who is not, where it stands
  · every section ends with a take-away (a bolded line)
  · the article closes with an action, not with "thanks for reading"
  · the phrases the house style bans are gone

Exit code is 1 when something is off, so it can sit in a pipeline.

    scripts/check-articles.py [docs-dir]
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

# **The phrases that never make it into an article** —— 开门见山 skill 的
# 「两个 bad smell」与几处被点名过的直译腔。
BANNED = [
    "值得带走",
    "几个会绊到人的地方",
    "咬你",
    "值得注意的是",
    "不仅仅是",
    "众所周知",
    "消费这个包",
    "借用系统那份运行时",
    "把这团东西理顺",
]

# **The first screen: a bolded first sentence, then the three items.** ——
# 标题与第一屏就是读者的全部决策依据（技术文章写作 skill 第一节）。结论在加粗
# 的首句里，受影响与当前状态在下面那三条里。
FIRST_SCREEN = ["受影响", "不受影响", "状态"]


def text_of(html: str) -> str:
    """The body as plain text — tags out, entities in."""
    body = re.sub(r"<script.*?</script>", " ", html, flags=re.S)
    body = re.sub(r"<!--.*?-->", " ", body, flags=re.S)
    body = re.sub(r"<[^>]+>", " ", body)
    body = body.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")
    return re.sub(r"\s+", " ", body).strip()


def check(path: Path) -> list[str]:
    """What is wrong with this article (empty list means it passes)."""
    html = path.read_text(encoding="utf-8")
    problems: list[str] = []

    # --- the metadata agrees with itself ---
    def one(pattern: str) -> str | None:
        found = re.search(pattern, html, re.S)
        return found.group(1).strip() if found else None

    title = one(r"<title>(.*?)</title>")
    og = one(r'<meta property="og:title" content="(.*?)">')
    twitter = one(r'<meta name="twitter:title" content="(.*?)">')
    headline = None
    for block in re.findall(r'<script type="application/ld\+json">(.*?)</script>', html, re.S):
        if '"headline"' in block:
            headline = json.loads(block)["headline"]
    if title and og and title != og:
        problems.append("og:title 与 <title> 不是同一句")
    if title and twitter and title != twitter:
        problems.append("twitter:title 与 <title> 不是同一句")
    if title and headline and title != headline:
        problems.append("JSON-LD 的 headline 与 <title> 不是同一句")

    desc = one(r'<meta name="description" content="(.*?)">')
    og_desc = one(r'<meta property="og:description" content="(.*?)">')
    if desc and og_desc and desc != og_desc:
        problems.append("og:description 与 description 不是同一句")

    # --- the code blocks say their language ---
    bare = len(re.findall(r"<pre><code>", html))
    if bare:
        problems.append(f"{bare} 个代码块没有语言标识（```bash / ```text）")

    # --- the tables sit in a wrapper ---
    tables = len(re.findall(r"<table>", html))
    wraps = len(re.findall(r'<div class="table-wrap">', html))
    if tables != wraps:
        problems.append(f"{tables - wraps} 张表没有包在 table-wrap 里")

    # --- the first screen says the four things ---
    # **The lede and the list right after it** —— 标题下面那两处才是读者看的
    # 第一屏；页头页脚不算。
    lead = one(r'<p class="page-lede">(.*?)</p>')
    # **The list right after the lede** —— 正文里的第一张清单就是那三条。
    first_list = one(r'<article class="post-body">(?:(?!<ul>).)*?<ul>(.*?)</ul>')
    opening = text_of((lead or "") + " " + (first_list or ""))
    missing = [word for word in FIRST_SCREEN if word not in opening]
    if missing:
        problems.append("首屏没交代：" + "、".join(missing))
    if lead and "<strong>" not in lead:
        problems.append("首屏第一句没有加粗")

    # --- every section ends with a take-away ---
    # **A bolded line in the section** —— 加粗的句子就是那句 take away。
    sections = re.findall(r"<h2>(.*?)</h2>(.*?)(?=<h2>|</article>)", html, re.S)
    without = 0
    for _title, section in sections:
        strong = re.findall(r"<strong>(.*?)</strong>", section, re.S)
        if text_of(section) and not any(len(text_of(one_bold)) >= 4 for one_bold in strong):
            without += 1
    if without:
        problems.append(f"{without} 个小节没有加粗的 take away")

    # --- the article closes with an action ---
    # **The last section** —— 结尾那节里得有动作，不是「感谢阅读」。
    last = sections[-1][1] if sections else ""
    tail = text_of(last)
    if tail and not any(word in tail for word in ("现在", "今天", "下一步", "开始", "命令", "试")):
        problems.append("结尾不是「现在就用」的动作")

    # --- the banned phrases ---
    whole = text_of(html)
    for phrase in BANNED:
        if phrase in whole:
            problems.append(f"出现了禁用说法：{phrase}")

    return problems


def main() -> int:
    docs = Path(sys.argv[1] if len(sys.argv) > 1 else "service/docs")
    articles = sorted(docs.glob("blog/*/index.html")) + sorted(docs.glob("zh/blog/*/index.html"))
    if not articles:
        print(f"no articles under {docs}", file=sys.stderr)
        return 1

    failed = 0
    for article in articles:
        problems = check(article)
        label = str(article.relative_to(docs))
        if problems:
            failed += 1
            print(f"✗ {label}")
            for problem in problems:
                print(f"    · {problem}")
        else:
            print(f"✓ {label}")
    print(f"\n{len(articles) - failed}/{len(articles)} articles pass")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
