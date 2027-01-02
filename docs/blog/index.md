---
title: Blog — storage measurements for a small VPS
description: Web-analytics storage under measurement: what a page view costs on disk, how many requests a 1 vCPU box takes, and which backend to pick.
og_description: How web-analytics storage behaves under measurement: how much disk a page view costs, how many requests a 1 vCPU box takes, where to put your event properties, and which backend to pick — with the method written down.
og_type: website
json_type: Blog
json_name: The Sumimi blog
section: Blog
date: 
date_label: 1 January 2027
read: 9 min read
lede: What a website analytics product costs on a small VPS, measured one question at a time:
          how much disk a page view takes, how much traffic a single core serves, where the event
          properties belong, and which storage backend to run on. Every number comes with the
          method and the traps that produced it, so you can check it — or repeat it on your own
          data.
heading: Blog — storage measurements for a small VPS
article: none
---

[中文版](../zh/blog/)

## Where to start

Fourteen posts, arranged newest first. If you want to be walked through it,
read them in this order instead — and the order is by **the question you
have**, not by the date.

> First three, if you are deciding whether to switch
>
> **1 · [Your Postgres disk fills up and never gives the space back — the same
> disk now holds seventy-two years of history](leaving-umami/)** — the problem
> in two symptoms: a disk that fills up and never gives the space back, and
> panels that stutter. Read this one first because it is the shortest and it
> names what the other eleven are about.
>
> **2 · [The same rows in 50.8 MB against 1,110.6 MB](duckdb-vs-postgresql/)** —
> the headline number, with all seven stores on the same rows and the mechanism
> behind the gap. **This is the post to read if you only read one**: it carries
> the dataset, the read times, and the write times where PostgreSQL wins.
>
> **3 · [Four storage backends — when to use which](why-four-backends/)** — what
> each engine is for and what it costs, so the switching decision is not a
> guess.
>
> Then, **if you are moving your data**: [Moving a umami database
> across](after-the-migration/) — measured on a real three-and-a-half-year umami
> instance. And **if you want the reasoning behind the numbers**: [The six
> principles behind our storage](the-retrospective/) — the short version, with a
> link from each principle to the experiment that measured it.

> Then three more, if you are sizing a machine or tuning your own data
>
> **4 · [How much traffic can a 512 MB / 1 vCPU server
> take?](how-much-traffic/)** — the measured ceiling, the memory knob, and the
> two traps that made the first answer wrong.
>
> **5 · [Can you pick the compression per column?](duckdb-compression/)** — the
> answer is no, on all 51 columns; and the knob that does work is the unit of
> your timestamps. This one is the most directly applicable to your own data.
>
> **6 · [The sort key is worth 8.5% in Parquet and 1.6% in
> DuckDB](the-sort-key/)** — the cheapest change available, and how to tell
> which of the two numbers applies to you.
>
> The rest are the long tail: [why a column store](why-duckdb/), [where event
> properties live](where-the-properties-live/), [how the storage changed version
> by version](version-by-version/), [the SQLite mode we measured and did not
> ship](sumimi-lite/), [the macOS floor we support, and how we check
> it](the-macos-floor/), [the Linux floor, and the three ways out of
> it](the-linux-floor/).

## All fourteen posts

::: post-list

::: card list h2 | [Your program won't start on Debian 11 — the engine was compiled against a newer glibc](the-linux-floor/)
::: meta 2027-01-01 | 1 January 2027 | 9 min read
**After reading it you will know** whether this affects you at all, why a
program built against our published engine refuses to start on an older Linux,
what the floor costs, and the one command that checks your own binary.
:::

::: card list h2 | [Your program won't start on macOS 15 — the engine borrows the host's C++ runtime](the-macos-floor/)
::: meta 2026-12-25 | 25 December 2026 | 9 min read
**After reading it you will know** whether this affects you at all, why a
program built against our published engine refuses to start on macOS 15, what
the fix costs, and the one command that checks your own binary.
:::

::: card list h2 | [Your analytics data should cost 21 bytes per page view: three checks tell you if yours does](the-retrospective/)
::: meta 2026-12-05 | 5 December 2026 | 6 min read
**After reading it you will know** what we believe about the shape of
analytics data and which number holds up each belief — and be able to check
any one of them against the experiment behind it.
:::

::: card list h2 | [One clause shrinks Parquet history by 8.5% — the same key is worth 1.6% in DuckDB's own file](the-sort-key/)
::: meta 2026-12-04 | 4 December 2026 | 12 min read
**After reading it you will know** whether the order your rows are written
in is worth changing where your history lives, and how to find out which of
the two numbers is yours.
:::

::: card list h2 | [Inlining your event properties shrinks their storage by 97% — the EAV table still wins every read](where-the-properties-live/)
::: meta 2026-12-03 | 3 December 2026 | 13 min read
**After reading it you will know** what putting your event properties in the
event row costs and buys — 97% of the space, 33% of the write time, and
whether a read has to join.
:::

::: card list h2 | [One command moves your umami database across, and it lands 41.8× smaller on disk](after-the-migration/)
::: meta 2026-12-03 | 3 December 2026 | 9 min read
**After reading it you will know** what your umami database weighs before
you move it, after each step, and at the end — and which three levers decide
the number.
:::

::: card list h2 | [Every storage change we shipped, measured: the event row went from 44.44 to 16.26 bytes (−63%)](version-by-version/)
::: meta 2026-12-03 | 3 December 2026 | 11 min read
**After reading it you will know** what the current shape of your data is,
and what each of the six changes that got it there bought and gave up.
:::

::: card list h2 | [Same rows, four databases: DuckDB needs 21.9× less disk than PostgreSQL](why-four-backends/)
::: meta 2026-12-02 | 2 December 2026 | 10 min read
**After reading it you will know** what each of DuckDB, ClickHouse,
PostgreSQL and SQLite is for, what it costs you, and whether switching is
worth it.
:::

::: card list h2 | [SQLite writes 3.2–4.2× faster than DuckDB but reads 15× slower](sumimi-lite/)
::: meta 2026-12-02 | 2 December 2026 | 10 min read
**After reading it you will know** that writing 3.2–4.2× faster than DuckDB
is possible, why it is not what Sumimi does, and which idea we kept from it
anyway.
:::

::: card list h2 | [Don't tune DuckDB's compression — the timestamp unit is worth 9.2%](duckdb-compression/)
::: meta 2026-11-29 | 29 November 2026 | 9 min read
**After reading it you will know** that the per-column compression knob is
not worth turning, and that the lever that works is the unit of your
timestamps.
:::

::: card list h2 | [The same traffic costs 22× the disk in PostgreSQL](duckdb-vs-postgresql/)
::: meta 2026-11-26 | 26 November 2026 | 9 min read
**After reading it you will know** the headline number and the mechanism
behind it: four engines, the same 2,767,665 event rows, one machine, one round
— and the one axis where PostgreSQL wins.
:::

::: card list h2 | [Your Postgres disk fills up and never gives the space back; the same disk now holds seventy-two years of history](leaving-umami/)
::: meta 2026-11-05 | 5 November 2026 | 7 min read
**After reading it you will know** which two symptoms come from the same
cause, and why the fix was a storage engine rather than another analytics
tool.
:::

::: card list h2 | [One page view costs 4 750 bytes on PostgreSQL and 55.6 on DuckDB — 50–85× more history on the same disk](why-duckdb/)
::: meta 2026-11-06 | 6 November 2026 | 9 min read
**After reading it you will know** where the size difference between the two
engines actually comes from — and that the answer is not "the compression",
but "no indexes on a table that is only ever appended to".
:::

::: card list h2 | [A 512 MB VPS takes 8 000 requests a second — run it at that](how-much-traffic/)
::: meta 2026-11-09 | 9 November 2026 | 9 min read
**After reading it you will know** the rate a small box actually serves, why
the memory promise holds with room to spare, and that the CPU is what limits
you — with the method and the two traps written down.
:::

## How some of these fit together

- **[Why a columnar database](why-duckdb/) and [the same rows in 50.8 MB](duckdb-vs-postgresql/) are the same argument at two lengths.** The first is the
  mechanism — why a row store spends 68% of its space on indexes. The second is
  the measurement of that mechanism, on one dataset, with every store on it.
  Read the second for the numbers, the first for why they came out that way.
- **[Your Postgres disk fills up and never gives the space back — the same disk now holds seventy-two years of history](leaving-umami/) is the problem; [why a columnar database](why-duckdb/) is the answer.** The first is about a disk that
  fills up and panels that stutter. The second is about the storage decision
  that fixes both. Read them in that order.
- **[The six principles](the-retrospective/) is the index of the other six measurement posts.** Each principle
  links to the experiment behind it: the sort key, the properties, the shape,
  the append-only rule, the tiering, the timestamp unit. Read the short version
  first if you want the map before the territory.
- **[The SQLite mode we did not ship](sumimi-lite/) and [the cold tier](../storage/parquet-ifies-the-storage/) are the same idea at two stages.** The experiment was faster
  and was dropped; the idea it left behind became the cold tier, which shipped.
  The blog post is the experiment; the principle page is what survived it.

## What goes here

- **Posts** — a decision, the mechanism behind it, and the numbers that
  decided it.
- **Case studies** — a box, a site, a migration, and what the numbers looked
  like afterwards.
- **Data** — the measurements themselves, published as they are taken,
  including the ones that did not come out the way we expected.

The raw output of every measurement is in the repository, under [benchmarks/](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks), and the
architecture is in [AGENTS.md](https://github.com/sumimi-dev/sumimi/blob/main/AGENTS.md).

Sumimi / 数咪咪 is an independent open-source project. It is an open-source
alternative to Umami and implements the Umami v2 HTTP API; no Umami assets are
used. Licensed under the Apache-2.0 licence. Third-party names are referenced
nominatively.

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
  Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
  Apache-2.0 licence. Third-party names are referenced nominatively.
