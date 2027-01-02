---
title: Your analytics data should cost 21 bytes per page view: three checks tell you if yours does
description: What your analytics data costs on disk comes down to six storage rules. Ours is 21 bytes per page view — and three checks tell you if yours is.
nav: The retrospective
date: 2026-12-05
date_label: 5 December 2026
read: 6 min read
lede: **Your analytics data should cost about 21 bytes per page view on disk, and every one of the six claims below is a measurement that got it there.** What a web analytics product stores is **only ever appended to** — that single fact decides nearly everything after it: how the rows are ordered, how they are compressed, how they are queried, and when it is safe to delete. Below are six claims we settled by measurement, each with the number behind it.
---

If you run Sumimi on a small VPS, the number that decides whether you sleep at
night is how many bytes of disk each page view costs. **Ours is 21 bytes per
page view with the cold tier on** — and the six claims below are how we got
there. The decision behind that number is **what your event data actually
looks like on the disk**, and everything else follows from it — whether you
need indexes, whether you can change engines, what a backup has to contain,
and when it becomes safe to delete the hot tier. Each claim is a sentence you
can check, the number that holds it up, and a link to the experiment in full.
You do not have to read the six experiments to run the product; if you want to
know whether a particular design decision was measured or guessed, this is the
answer.

- **Who is affected:** anyone running the product on a small box — 512 MB of
  RAM, a 20 GB disk. If your worry is the disk filling up, the **Storage** row
  is yours; if it is the process being killed for using too much RAM, the
  **Memory** row is yours, and it is the one people forget.
- **Who is not affected:** readers who already have what they came for. The
  six claims do not change how you use the product, only how the data is stored;
  and if you never change the storage engine, claim ③ is reassurance rather than
  a task.
- **Where it stands:** all six claims are measured, not planned — four
  measurement rounds, each with its own article linked from the tables below,
  and the cold tier on by default (`SUMIMI_COLD_INTERVAL_SECS=3600`), so a fresh install already runs on the
  numbers in this article.

## What we optimise for: storage first, memory second, query speed last

These come first, because all six claims serve them. We set ourselves three
goals:

1. **Take storage as far as it goes** — so that a small VPS's disk can sit
  there for years without the service stopping for lack of disk
2. **Take query speed as far as it goes** — so that the VPS never answers so
  slowly that a fetch times out and the data comes back incomplete
3. **Peace of mind** — backups and rotation

The three goals map onto four priorities. This is not a league table, it is
the **order in which we design and measure**: storage first, then memory
must not explode, then write speed, and query speed last.

The four rows below are **four things to watch** — storage, memory, write
speed, query speed — not four kinds of machine and not four kinds of
deployment. Every one of them is a question you can have about the same one
binary running on a 512 MB box. The order of the rows is the order we were
willing to pay for them in, and the reason is on the same row.

The table puts the three goals, the four priorities and the numbers behind
them side by side. **The fourth column is the number**; the fifth is what
that thing looks like in the data, and the last column is the round that
measured it — follow it for the mechanism.

**Read the last column of the table as a condition, not as a source.** These
four numbers come from **four different measurement rounds**, each in its
own article — and this page's own rule, below, is that **sizes do not compare
across rows**. So the storage row's number and the query row's number were
never measured against each other, and you should not read them that way
either. What each row gives you is the number for *that* priority, with the
round it came from named in the last column; follow that link for the dataset,
the machine and the conditions behind that number.

Two words in that first row need defining. The **cold tier** is the layer
where history lives: the older data sits in **Parquet shards** (one file per
Parquet-format table slice), while the **hot tier** is the last few days,
still in the DuckDB file the server writes into. And **a million visits is
not a million page views**: that round's million visits carried **2,439,233
page views** — about 2.44 each. **Every byte figure in this article is per
page view**, so scale it by your page views, not by your visits.

|  | Goal | Priority | The number behind it | What it looks like in the data | Which round |
| --- | --- | --- | --- | --- | --- |
| **Storage** | storage taken as far as it goes | **1st** — storage first | a million visits: DuckDB with the cold tier is **50.8 MB**, PostgreSQL is **1,110.6 MB** — 21.9×. Against ClickHouse's **65.7 MB** the same round needs only **1.3×** less | the rows are sorted before they are written; history lives in Parquet shards | the four engines, one machine, one million visits — the scoreboard round of 4 December 2026, before the sort key; the key round of 5 December put our DuckDB cell at 50.6 MB ([conditions here](/blog/duckdb-vs-postgresql/)) |
| **Memory** | (it serves storage and query speed) | **2nd** — memory must not explode | properties inlined into the event row: **97.3% less on disk** (13,880,845 B → 375,063 B), at the price of a property filter going from 0.6 ms to 6.5 ms | three map columns inside the fact table, instead of a separate EAV table | the same properties, two shapes — [conditions here](/blog/where-the-properties-live/) |
| **Write speed** | (it serves storage and peace of mind) | **3rd** — write speed | SQLite writes the same rows **3.2–4.2×** faster than DuckDB and holds six times less memory under load (33 MB against 214 MB) | the hot tier commits in batches; the sorting is deferred to the moment the cold tier is built | the same rows through two write paths — [conditions here](/blog/sumimi-lite/) |
| **Query speed** | query speed taken as far as it goes | **4th** — query speed last | summary over a million visits: ClickHouse **20 ms**, DuckDB **114 ms**; the price is 1,025 s against 88 s for small-batch writes | the storage does not bend to one analysis; the queries that need to be fast get an index | one million visits, four engines — [conditions here](/blog/why-four-backends/) |

The way to read it: **the order on the left is the order in which we are
willing to pay for the number on the right.** Storage comes first because on
a small VPS the disk is the wall you hit first. Query speed comes last not
because it does not matter, but because before the data grows enough to make
queries hurt, the disk gives out.

For a reader on a small VPS, the practical version of that is: **read row one
and row two.** Row one (storage) is how much disk your history takes; row two
(memory) is the one that gets your process killed — and it is the one people
forget. Rows three and four (write speed, query speed) are the ones you feel
only when the site is busy, and on a small box the server keeps its memory
flat either way.

**On a small VPS the disk is the first wall and memory is the one that kills
the process — so read rows one and two; the other two only matter once the
site is busy.**

## The six claims, with the number behind each

These six are six faces of one thing: **how a web analytics product should
store event data**. Each row gives a sentence you can check, the single
number that holds it up, and the article with the full experiment — read the
first column, then the third.

**If you only want to know which one to act on, read row one and row two.**
Row one (order) is where the disk comes from; row two (the unit of the
timestamp) is the other half of it. The other four rows are there to explain
why the list is ordered the way it is.

|  | The claim | What it is | The number behind it | The detail |
| --- | --- | --- | --- | --- |
| **①** | [Order is the lever on compression](/storage/order-is-the-lever/) | a column store compresses by looking at the values it holds, so **the order the rows are written in is part of the data's shape** — and the key is the cheapest thing in a database to change: a clause in a `CREATE TABLE`, not a migration | same rows, same columns, one key changed: the Parquet shard goes **19.1 → 17.5 bytes a row (−8.5%)**, and the visits go from 24.0% to 99.9% sitting in one piece. **Which number to expect: 8.5% if your history is in Parquet, 1.6% if it is still in DuckDB's own file.** The cold tier is **on by default** (`SUMIMI_COLD_INTERVAL_SECS=3600`), so a fresh install is on 8.5% *(one dataset, one key changed — conditions in the linked article)* | [What a sort key is worth](/blog/the-sort-key/) |
| **②** | [The storage does not bend to the analysis demands](/storage/the-storage-does-not-bend/) | nobody can enumerate the reports that will be asked for later, so **the shape must not be designed around one of them**; the diverging demands are served with indexes, which sit beside the data and change nothing about how it is stored | **We built both and kept the second.** The same properties, once in a table of their own and once in three map columns: **375,063 B against 13,880,845 B** on disk, and **6.5 ms against 0.6 ms** to filter by a property value. We kept the three map columns — 37× less disk, for a filter that takes ten times longer *(same properties, two shapes, one machine — conditions in the linked article)* | [Where the properties live](/blog/where-the-properties-live/) |
| **③** | [The shape is written once](/storage/the-shape-is-written-once/) | the same rows have to live in DuckDB, SQLite, PostgreSQL and ClickHouse, and each engine contributes **only its own spelling** — so a migration is a change of backend, not a rewrite | the conformance tests prove it: each backend is compared row by row against a truth the dataset computes for itself in plain Rust — **not backend against backend**, because a test that only compares two of them proves they agree and both could be wrong the same way; the cost is written down where it is paid: PostgreSQL's property columns are `JSONB`, which drops the value's type. **For someone who never changes the storage: this is the reason an upgrade is an upgrade and not a migration.** The rows you have are the rows you keep, in every version *(the conformance suite — conditions in the linked article)* | [Why four backends](/blog/why-four-backends/) |
| **④** | [Append-only data is where the column store wins](/storage/append-only-is-the-dividend/) | a row store carries overhead on every row (header, null bitmap, alignment) and stores a repeated value again and again; **the repetition is exactly what the column store eats** — and that advantage only exists while the data is append-only | same rows, same machine, one round: DuckDB with the cold tier **50.8 MB** · ClickHouse **65.7 MB** · PostgreSQL **1,110.6 MB** · umami on PostgreSQL **3,406.0 MB** *(one million visits, one machine — conditions in the linked article)* | [DuckDB against PostgreSQL](/blog/duckdb-vs-postgresql/) |
| **⑤** | [The storage problem can be solved by Parquet-ifying it](/storage/parquet-ifies-the-storage/) | a row store writes fast and reads slowly, a column store the other way round — but **the hot copy is temporary**: the hot days in a row store, the history in Parquet, the queries in the columnar engine | SQLite writes **3.2–4.2×** faster than DuckDB; the same history as Parquet is **52.9 MB** and DuckDB reads it in **0.03 s** *(the SQLite round, one dataset — conditions in the linked article; note this 52.9 MB is a different dataset from the 50.8 MB in the storage row above, so the two do not compare)* | [SQLite writes fast](/blog/sumimi-lite/) |
| **⑥** | [The unit of a timestamp is the lever](/storage/the-unit-is-the-lever/) | **Bit-packing** means storing each value in a fixed number of bits, chosen from the range the column can hold — so a column of timestamps from 0 to 10 needs ten bits per value, however jittery the values are. Truncating the values buys nothing; changing the unit takes ten whole bits off the width | `created_at`: microseconds **3.98 bytes a row** (31.8 bits) → milliseconds **2.65 bytes** (21.2 bits); the same values merely truncated to milliseconds are still **3.98 bytes**. On the whole instance **−9.2%**, with the query times unchanged *(the compression round, one dataset — conditions in the linked article)* | [DuckDB's compression knobs](/blog/duckdb-compression/) |

**What decides the bytes on your disk is the order, the unit and the shape;
what decides how fast a query is an index; what decides whether you can change
engines is that one shape that is written once — three separate things, and
each one is manageable on its own.**

## How every number was measured, and how to read it

Every number above was measured, not estimated. Three rules about how, and if
you follow them you will not misread a figure.

- **Each set of numbers was measured in its own round**, so sizes do not
  compare across rows — a number only compares against the numbers in the same
  article. Every article says where its own numbers stop applying.
- **Every number carries its conditions**: how many rows, which machine, which
  tier, which version. A number without its conditions is not a number, it is an
  impression.
- **The raw output is in the public repository's [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) directory**, and the
  method is written in each article — you can run it yourself, or point it at
  your own data.

One more thing is worth saying plainly: **every number above sits on top of a
trade that was lost somewhere**. Inlining the properties saved 97.3% of the
disk and cost a filter ten times slower; the column store saved 21.9× the disk
and cost small-batch writes 1.5× slower (88.1 s against 58.3 s), while
ClickHouse's summary is 4.3× faster at 11× the small-batch write cost (1,025 s
against 88 s). A measurement that only reports the winning half is not a
measurement, so the losing half is written down too.

**A number without its conditions is not a number, it is an impression — and
every figure here comes with the round that produced it.**

## Your traffic and your disk: 21 bytes per page view

The numbers above are measured in **a million visits**, which is a lot more
than a personal blog sees in a year. Here is the same measurement scaled down
to you. That round's million visits carried **2,439,233 page views** and
took **50.8 MB** with the cold tier on — so **about 21 bytes on the disk
per page view**, and everything scales from there.

| Your site | A year of it | What a 20 GB disk holds |
| --- | --- | --- |
| 100 page views a day | **0.73 MB** | more than 28 000 years |
| 500 page views a day | **3.7 MB** | more than 5 600 years |
| 1 000 page views a day | **7.3 MB** | about 2 800 years |
| 10 000 page views a day | **73 MB** | about 280 years |

Those last numbers are deliberately absurd: they are what you get if nothing
ever deletes anything, which is the point. **The disk on a small VPS is not
the problem for an ordinary site** — a personal blog with 500 views a day
writes under 4 MB a year. What fills a disk is a crawler, a bot loop, or a
site with a hundred times the traffic. If your numbers look like the bottom of
this table, your disk will not be what wakes you up at night; the [memory](/blog/how-much-traffic/) will.

Two caveats on the arithmetic. This is the **DuckDB-with-the-cold-tier**
number from one measurement round; **in that same round, the same million
visits took 121.4 MB before the history was folded into the cold tier** — so
if your history is still in DuckDB's own file, multiply the third column by
2.4 instead. That is the state of an install whose cold tier is switched off
(`SUMIMI_COLD_INTERVAL_SECS=0`) — the default is `3600`, so a fresh install is on the smaller number. And
it counts the rows only — the indexes and the operating system's own files are
not in it.

**At about 21 bytes per page view, an ordinary site's history fits on a disk
you will never think about again — what fills a disk is a crawler or a bot
loop, not a blog.**

## Six sentences to remember

If you remember six sentences, these are the six:

1. Event data is append-only — that is the **premise** the column store's
  advantage rests on, not a negotiable assumption.
2. To save disk, look at the **order** first (one key change is worth 8.5% on
  Parquet, 1.6% in DuckDB's own file) and at the **unit of the timestamp
  column** (9.2% of the instance), before anything else.
3. To save disk, **do not reshape the storage around one analysis**; hand the
  diverging demands to indexes.
4. For the properties on an event row, **three map columns** save 97.3% of the
  disk against a table of their own — and that kind of filter gets ten times
  slower.
5. To change engines, **do not rewrite** — when the shape is written once, a
  migration is a change of backend. And if you never change the engine at all,
  that is the same fact read the other way: **an upgrade is an upgrade, not a
  migration**.
6. To write faster, **SQLite is 3.2–4.2× faster than DuckDB**; keeping the hot
  days in a row store and the history in Parquet is a road that works.

For the full experiment behind any of them — how it was set up, how many
rounds it took, where it went wrong, what it cost — start from the last column
of the table above.

**Event data is append-only; the order, the unit and the shape decide the
bytes, an index decides query speed, and one shape written once decides
whether you can change engines.**

## What you can check yourself right now

Three things you can look at on your own box, right now, with what you already
have installed.

1. **How much disk your history is actually taking.** *This one is only useful
  once you have installed Sumimi and have some traffic in it* — before that
  there is nothing to measure. The data is one directory and one file per site.
  The site files sit **flat** in one directory, named `s_<id>_<hash>.duckdb` — there are no
  subdirectories under it:

  ```bash
  du -sh /var/lib/sumimi/
  du -sh /var/lib/sumimi/data.duckdb.sites/*.duckdb
  ```

  Divide the second number by the number of **page views** in `sumimi summary <site-id> --from 30d` and you have
  your own **bytes per page view** — the number this whole article is about.
  Ours is 21 bytes with the cold tier on; if yours is three hundred, something
  in your deployment is storing more than the rows.
2. **Whether your history is in Parquet or still in DuckDB's own file** —
  because that decides whether claim ① is worth 8.5% or 1.6% to you. *Again,
  this needs an instance that has been running*:

  ```bash
  find /var/lib/sumimi -name '*.parquet' | head
  ls -R /var/lib/sumimi/data.duckdb.sites/ | head -30
  ```

  Parquet files under the data directory mean the cold tier is on and 8.5% is
  the number to expect. If everything is one `.duckdb` file, you are looking at
  DuckDB's own storage and the same change is worth 1.6%. The [sort key article](/blog/the-sort-key/) has the two
  side by side.
3. **Whether the properties are inlined or in a table of their own** — claim
  ②'s 37× difference. Ask the server for one raw event. *This one needs a
  running instance and an API token*:

  ```bash
  curl -s https://your-analytics.example.com/api/websites/<site-id>/events \
    -H "authorization: Bearer $TOKEN" | head -c 400
  ```

  If each event comes back with its properties already attached in a `data` object,
  they are inlined in the row (the small side of claim ②). **That is the only
  shape there is today** — the properties are always inlined in the event row,
  so one call is all it takes.

And the one decision those three checks lead to: **do you need a retention
window?** The default is to keep everything (`SUMIMI_RETENTION_DAYS=0` means keep forever); set it
to a number of days and `sumimi prune` enforces it. On the numbers above, an ordinary
site does not need one. A site with a crawler on it does, and that is where
the disk goes.

Further reading: [the six principles in full](/storage/) (one page each, the mechanism expanded) · [all the articles](/blog/) · [version by version](/blog/version-by-version/) (what
each release moved, and what it cost) · [after the migration](/blog/after-the-migration/) (what someone else's database
weighs once it is in ours).

**And if you have not installed it yet:** install it first, let it collect a
little traffic, then run the first check above — `du -sh /var/lib/sumimi/data.duckdb.sites/*.duckdb` — and divide it by the
page views from `sumimi summary <site-id> --from 30d`. Around **21 bytes** means the deployment is right. If
it comes out at several times that, something in your setup is storing more
than the rows — which is the one thing all six claims above are about.

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
