# The blog's review process

**The blog is written by one voice and checked by three others.** The three are
subagents, each with one angle, so that a sentence has to survive three
different readings before it goes out.

## The standard it is measured against

`edwinjhlee/ai` → `skills/tech-writing/` and
`skills/开门见山-客户价值第一标题无废话文章写法/`. The parts that matter here:

- **结论先行** — the first screen says the conclusion, who it affects, who it
  does not, and where it stands.
- **去 AI 味** — no template sentences, no "not X, but Y" as a reflex, no
  sentence that only restates the heading.
- **没有无意义的 promotion** — praise that carries no fact is cut; the numbers
  are the argument.
- **零细节损失** — every number, command, error message, issue number and file
  name survives the rewrite.
- **事实不许自相矛盾** — the same quantity does not get two values.

## The three reviewers

| 谁 | 看什么 | 输出 |
|---|---|---|
| **读者** | 标题与首屏能不能说出「这解决我什么问题、值多少、我现在该做什么」；哪些句子是空的 promotion（自夸、安慰、把你写进故事里、结尾的客套） | 位置 → 问题 → 改写后的句子 |
| **不信的人** | 这是厂商在写自己的产品 —— 哪句是推销、哪句比证据大、哪句把产品名换掉也一样 | 位置 → 问题 → 改写后的句子 |
| **校读 + 复核** | 中英是否说同一件事；同一个数有没有两个值；定性有没有被旁边的数字推翻；错字与病句 | 位置 → 问题 → 改写后的句子 |

**They review the same articles, from different angles.** Their findings are
merged into one list per article, and one rewrite answers them all — the
rewrite does not have to be three separate edits.

## Then the two role-plays

After the rewrite, two personas read the title and the first screen only, and
answer: what problem does this solve, what is it worth, what do I do now.
They are given **no writing intent** — if they cannot say all three, the
title or the first screen is what changes.

- **初级读者** — 自托管者，搜「盘满了」找过来，三十秒。
- **下游发包的人** — 链我们预编译引擎包的人，十分钟，要知道自己该做什么。

## The order of work

1. **The Markdown is the source.** Every page has one: `docs/<page>/index.md`
   and `docs/zh/<page>/index.md`; the HTML is built from it. The articles are
   built by `scripts/build-blog.py`, the rest by `scripts/build-pages.py`.
2. **Fix the facts first.** A rewrite that covers a contradiction hides it.
3. **Then the prose**, in the order the reviewers listed it.
4. **Fold, build, check**:
   ```
   python3 scripts/fold-md.py docs/<page>/index.md docs/zh/<page>/index.md
   python3 scripts/build-blog.py
   python3 scripts/build-pages.py
   python3 scripts/check-articles.py
   ```
   The folding tool has to be the renderer's other direction, or the line
   breaks drift.
5. **The record goes into the issue** — what each reviewer said, what changed,
   what was left on purpose.

## The pages that are not articles

The documentation pages — install · api · cli · faq · memory · tracker ·
self-host · privacy · telemetry · docs · storage — are **Markdown too**;
`scripts/build-pages.py` renders them. The homepage and the 404 stay
hand-written HTML: they are the front door and the error page, and their
layout is the design.

Two rules that only apply to those pages:

- **Before correcting a page about what the product does, read the code.**
  The privacy page said the query string was dropped; `config.rs` defaults
  `SUMIMI_KEEP_QUERY` to `true`. The page was wrong, and the code was right.
- **The metadata copies.** The articles carry one string in six places; the
  index pages carry a short `description` and a longer `og:description`. Both
  languages must say the same thing in their own words — and the page's own
  numbers must be the ones the article it links to uses.

**After a change to one of those pages, compare the text with the version
before it** — strip the whitespace and compare character by character. That
is how the conversion was checked: sixty-four pages, and only five differ
from the hand-written ones — and each of those five differs because it got
better.

## What is never touched

- Every number, percentage, byte count, duration, version number, command,
  error message, issue number, product version and file name.
- The table structure and the table contents.
- The URL of every page. Every page is `index.md` rendered to `index.html`
  at the same path, so the path never changes.
- The old `docs/` pages' HTML — they are published from the same files the
  server serves at `/docs`.
