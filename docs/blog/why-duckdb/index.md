---
title: One page view costs 4 750 bytes on PostgreSQL and 55.6 on DuckDB — 50–85× more history on the same disk
description: The same rows in two engines: 4 750 bytes per page view on PostgreSQL, 55.6 bytes on DuckDB — 85× on synthetic data, about 50× on a real site. Where the difference comes from, and why the fact table carries no index.
date: 2026-11-06
date_label: 6 November 2026
read: 9 min read
lede: **Your analytics disk decides how much history you can keep, and the storage
                engine decides the disk: one more page view costs 4 750 bytes on PostgreSQL and
                55.6 bytes on a columnar engine — 85× on synthetic data, about 50× on a
                real site.**
                Switching to a columnar engine does not change your frontend or your tracking
                script — we implement the Umami API, so the same snippet keeps working. What it does
                change is the space, and that difference is what decides whether a small disk holds a
                year of history or a month. It comes from neither the compression nor the columnar
                layout alone. The rows are the same and the 26 fields are the same; only the storage
                is different.
---

- **Who is affected:** self-hosters running Umami — or any PostgreSQL-backed web
  analytics — on one small box, where the disk only ever grows and the question
  is whether it holds a year of history or a month.
- **Who is not affected:** nobody has to touch their frontend or their tracking
  script — the Umami v2 HTTP API is implemented, so the same snippet keeps
  working. And if you are after a database that wins on single-key lookups, a
  row store wins there: SQLite is 2.9× to 25× faster than DuckDB on sessions and
  on the event log.
- **Where it stands:** Sumimi is open source under the Apache-2.0 licence, and
  every number below was measured on the same rows in two engines — the
  marginal-cost round in this post and the whole-database round of 2026-12-01
  (v0.7.0). The file to check is already on your own box: `sumimi compact --db /var/lib/sumimi/sumimi/data.duckdb`.

**Which number should you take away?** The **85×** on synthetic data and the
**about 50×** on a real site — the marginal cost of one more page view. The
other multiples in this post (50, 23, 28, 61) are the same finding cut at
different edges: the same traffic, the same rows, the same two stores. If you
are sizing a disk, the slope is the number that matters, because that is what
your next month of traffic adds. The [last section](#what-you-can-check-yourself) turns it into your own number.

**One more thing before the numbers, because it is what you are actually
deciding.** If you are moving from Umami: Umami's fact table is called `website_event`,
and so is ours — the same name for the same thing, so a row that came from
Umami sits in ours and the two tables can be read as one. The [leaving Umami](/blog/leaving-umami/) post is the
other half of this one: what it looks like from the inside a growing Umami
install.

This post takes the 85× apart, table by table: what the row store spends its
space on, what the compression is really worth, what the fact table should
(and should not) carry, and what it costs to get there.

## The number to measure is the cost of one more row, not the size of the file

Comparing two stores is only fair if you measure the **marginal cost**: how
much space does one more row take? Every file carries a fixed overhead, so
measuring a 10 000-row database against a 1 000 000-row one and taking the
slope removes it.

The table below is the whole comparison: one row per engine, one number in it.
Read the second column only — the first is just the name of the store.

| The engine | The marginal cost per page view |
| --- | --- |
| Umami + PostgreSQL | **4 750 B** |
| Sumimi + DuckDB | **55.6 B** |

**The unit is the page view.** Our dataset is 999,890 visits and 2,439,233
page views — 2.44 page views to a visit — so every per-page-view figure in
this post is per page view, not per visit.

Put in plain words: one more page view costs PostgreSQL 4 750 bytes and DuckDB
55.6 bytes, so **85×**. In the raw files, the same 100 000 page views are 453
MB on PostgreSQL and 4.8 MB on DuckDB.

**And which one you should quote: 85×, or about 50×.** The 85× above is the
**marginal cost on synthetic data with identical IDs**. On a **real site** —
with the 36-character UUIDs a server actually issues, and URLs and titles that
repeat the way yours do — the same measurement comes out at about **50×**. The
difference is the identifier format and how much your URLs and titles repeat.
**So promise 50–85×, and say which one you mean.** The [last section](#what-you-can-check-yourself) shows how to work
out roughly where your own site sits in that range.

**Keep the two calibers apart.** Those two numbers are **marginal costs** —
the slope of the size curve, with the fixed overhead removed. Later in this
post, and in the table at the end, two other numbers appear: **1 396 B** for
Umami + PostgreSQL and **50 B** for Sumimi + DuckDB. Those are
**whole-database figures** — the total on the disk divided by the page views
in it — so they carry the fixed overhead and they are not comparable with the
4 750 B and 55.6 B above. Same two stores, two different questions: the slope
answers "what does my next month cost?", the total answers "what does my disk
look like now?".

That comparison is only worth anything if the two sides hold the same data, so
we checked: the same 26 fields, compared one by one with an MD5 — all
identical, and the five Core Web Vitals summed to exactly the same values.
Same rows, same fields, different storage.

**One thing about the field counts, because two of them appear below.** The
**26 fields** are the event table as it stood in the comparison round: the
columns Umami's `website_event` and ours had in common. The **42 columns** are the
product's own schema in a later round — the same table, with the web vitals,
the properties and the geography added since. They are **the same table at two
points in its life**, not two different tables, and the 42-column round is the
later one. The schema has grown again since (it is wider today), but no number
in this post depends on the current column count. Where a number comes from
the later round, the text says so.

**Take away: the number that decides your disk is the cost of one more row — 4
750 bytes against 55.6 bytes, which is 85× on synthetic data and about 50× on
a real site.**

## Two thirds of PostgreSQL's space is indexes — and compression is not the reason

Here is a real 100 000-page-view dataset, taken apart table by table. The
table has one row per PostgreSQL table and four columns: the name of the
table, the number of rows in it, the total size on disk, and how much of that
size is indexes. Read the last column — it is the one that carries the story.

| The table | The rows | The total | Of which indexes |
| --- | --- | --- | --- |
| `session_data` (a key-value table) | 600 000 | 248 MB | 142 MB |
| `website_event` | 100 000 | 202 MB | 151 MB |
| `session` | 100 000 | 99 MB | 85 MB |
| **The total** | — | **557 MB** | **378 MB (68%)** |

In plain words: **two thirds of the space is indexes**. And that has nothing
to do with compression or columnar layout: a B-tree index entry costs 50–70
bytes whether the value in it is unique or repeated a million times. The
indexes are not smaller on a row store. They are just there.

The other half of it is structural: Umami stores session attributes in a
key-value table — one row per attribute per session — while Sumimi derives the
session and the visitor from the event table and stores neither. The table
data itself is 179 MB on PostgreSQL against 7.8 MB on DuckDB: **23×** for the
rows alone.

That 23× and the 85× are two different measurements, and they are not two
answers to the same question. The 85× is the *marginal cost* — the price of
one more row, with the fixed overhead removed. The 23× is the *table data* on
a fixed dataset, so it still carries that overhead. It also compares two
schemas that are not the same: Umami keeps session attributes in a separate
key-value table and maintains thirty indexes, while Sumimi keeps one **fact
table** — the single table the events themselves live in, `website_event` — and no index
on it. So 23× is not our multiplier against Umami — it is the row data of one
schema against the row data of another, before indexes are counted on either
side. The 85× is the number this post is about.

**Take away: on this fixed dataset, indexes are 68% of PostgreSQL's space (the
marginal-cost round did not measure the index share on its own) — a row store
pays for its indexes whether the values in them repeat or not.**

## Compression on its own is worth 2.2–5.6× — and that is not where the 85× comes from

Compression is real, and it is worth measuring rather than assuming. These
three rows are **the same DuckDB file** — the same schema, the same 100 000
page views — with only the repetitiveness of the data changed. The first
column says how realistic that data is; the second says what one page view
then costs.

| How realistic the data is | The size per page view |
| --- | --- |
| synthetic (5 000 URLs, 2 000 titles, half the columns null) | 36.8 B |
| **real (50 000 long URLs, 20 000 titles, UTM filled, 33% click ids)** | **81.4 B** |
| worst case (100 000 unique hashes, no repetition at all) | 204.6 B |

"Highly repetitive data compresses well" is worth **2.2–5.6×** on its own. So
it is a real effect — just not the one the 85× comes from.

**Take away: repetition is worth 2.2–5.6× by itself — a real effect, and not
the source of the 85×.**

## Once the file is small, the panels answer in milliseconds

The same batch of queries, the same data, run on two engines: DuckDB and
SQLite — the latter being another backend, for teams who want an ordinary
database file. The last row is not a query at all: it is the file on disk.
Read the last column for the ratio; the milliseconds are there so you can see
the absolute cost.

| The panel | DuckDB | SQLite | The ratio |
| --- | --- | --- | --- |
| summary | 8.3 ms | 234.7 ms | 28× |
| timeseries | 5.1 ms | 97.0 ms | 19× |
| top 50 pages | 1.4 ms | 70.9 ms | 51× |
| referrers | 2.1 ms | 68.7 ms | 33× |
| browsers | 3.8 ms | 120.3 ms | 32× |
| countries | 3.7 ms | 115.3 ms | 31× |
| sessions (50) | 6.2 ms | **2.2 ms** | SQLite 2.9× faster |
| event log (50) | 2.5 ms | **0.1 ms** | SQLite 25× faster |
| the file on disk | 6.8 MB | 77.8 MB | 11× |

In plain words: the panels answer in milliseconds on DuckDB and in tens to
hundreds of milliseconds on SQLite, and the file underneath is 11× smaller
too.

**The last two rows are the exceptions, and they are worth stating.** Sessions
and the event log are the two places where **SQLite is faster** — a row store
answers a small keyed lookup without scanning a column. That is the trade in
the other direction: a row store wins on point lookups, a column store wins on
aggregates over many rows.

SQLite is not the villain here — it is the other end of the same trade-off. It
is a row store with a page cache, it is a fine database, and it is not what a
columnar engine is for. It ships alongside, for the teams who want an ordinary
database file. But for a table like the fact table above — 42 columns in that
round, only ever appended to and read one column at a time — DuckDB is the
right shape.

**Take away: on the panels DuckDB answers in milliseconds and the file
underneath is 11× smaller — while SQLite stays the faster choice for the two
point-lookup cases, sessions and the event log.**

## The fact table carries no index, because the index bought a cliff instead of speed

DuckDB has **zonemaps** — one min and one max per column per row group — and
they come for free with the data. A zonemap is what lets the engine skip a
whole row group without reading it: if the rows you want are all after 10:00,
every row group whose max is before 10:00 is skipped without being opened. On
this table they were enough: the query plans were identical to PostgreSQL's,
and the scan times were identical too (0.005 s over 2 million rows).

But the schema had `website_event.event_id BIGINT PRIMARY KEY`, and DuckDB 2.0 turns that into an on-disk **ART
index** — a balanced tree of the index's keys, written to the file and
searched one key at a time. Measured on the real 42-column schema at 100 000
page views, one row per variant of the table. The three columns after the name
are the three costs of the index: disk, write throughput, and query time.

| The table | The disk | The write | The query |
| --- | --- | --- | --- |
| with a primary key | +1.0 MB (+10.5 B per page view) | +9% | the same (0.92–1.07× — within the ±8% measurement noise, consistent with the 0.92–1.07× spread) |
| without one | — | — | the same |

In plain words: the index costs 1 MB of disk and 9% of the write throughput,
and buys nothing measurable on the query side.

So what it bought instead was **a cliff**, not speed:

> **The reason the fact table carries no index**
>
> Loading the same rows in bulk into a table *with* a primary key needs a **~1
> GB memory budget** — at 128 MB, 256 MB and 512 MB it runs out of memory, and
> chunking does not save it: it dies at the 13-millionth row. The same rows into
> a table *without* one need **128 MB**, which is the budget the server already
> uses. **That 1 GB is the peak of a bulk import, not the resident size** — a
> server taking requests one at a time does not sit at 1 GB.
>
> That is the whole argument. An index on a table that is only ever appended to
> buys no measurable speed, and it creates a path that only explodes on a 512 MB
> box, only at scale. It also costs **15% of the disk on synthetic data and 9.5%
> on real site data** — the same +10.5 bytes per page view, a bigger share of a
> smaller file. The index came out.

**Take away: the index cost 1 MB of disk and 9% of the write throughput,
bought no measurable query speed, and put a ~1 GB memory cliff on a 512 MB box
— so the fact table carries no index.**

## Three decisions, each measured rather than assumed

Three decisions, each measured rather than assumed. This is the list:

- **A columnar engine instead of a row store.** This is where the marginal cost
  drops from 4 750 B to 55.6 B per page view. It is also where most of the 68%
  of PostgreSQL's space that goes to indexes comes from, because a row store
  needs the indexes and a column store does not. **That 68% is the fixed
  dataset's index share**; the index share of the marginal-cost round was not
  measured on its own.
- **No indexes on the fact table.** DuckDB's zonemaps already prune the scan,
  the query plans were identical to PostgreSQL's, and the index cost disk, write
  throughput, and a ~1 GB memory budget on a 512 MB box.
- **Files instead of a server.** The engine is a file on disk, so there is
  nothing to install, secure, back up, or run out of memory.

Together they are why **a year of a million page views *a day* takes 18 GB
instead of 510 GB** — and why the panels answer in milliseconds instead of
seconds.

One sentence to keep: **the 85× is the columnar layout and the indexes
together** — not the compression, and not the layout alone. **On the fixed
dataset, indexes are 68% of PostgreSQL's space**; the index share of the
marginal-cost round was not measured on its own.

And one thing to reproduce it: measure the marginal cost, not the file size.
Take a small dataset and a large one on each engine, plot the file size
against the row count, and read the slope. That is how the fixed overhead gets
out of the way, and it is the only way the two numbers are comparable.

More on the same subject: [how much traffic a 512 MB / 1 vCPU server can take](/blog/how-much-traffic/) is the other measurement — the memory rule,
three machines and the measurement traps. The [memory and capacity](/memory/) reference has the tables
without the story.

**A later round, in a different caliber.** The numbers above are the marginal
cost; a later round (2026-12-01, v0.7.0) measured the **whole database**
instead, with one million visits on one machine: the same traffic took 3 406
MB on Umami v3 + PostgreSQL, **121.9 MB on DuckDB** (28×), and **55.6 MB**
with the archive job on (61×). The panels followed the storage — a summary
took 996 ms on PostgreSQL and 55 ms on DuckDB. The [home page](/) quotes that round; this
post quotes the marginal cost, because that is the question it answers.

**Take away: measure the marginal cost, not the file size — the slope is the
only way two stores' numbers are comparable.**

## Check the numbers on your own box now

**What your traffic actually costs on the disk.** Multiply your daily page
views by the per-page-view cost and you have the answer. The per-page-view
figures below are the measured ones from this post — 1 396 bytes on Umami +
PostgreSQL, and 50 bytes on Sumimi + DuckDB — what the disk actually took on
our dataset:

**Two things about those numbers.** They are the **whole-database caliber**
(the total on the disk divided by the page views in it), not the marginal cost
of 4 750 B and 55.6 B earlier in this post. And the unit is the **page view**:
our dataset was 999,890 visits and 2,439,233 page views — 2.44 page views to a
visit — so these figures are what you multiply your own page views by.

| your traffic | Umami + PostgreSQL | Sumimi + DuckDB |
| --- | --- | --- |
| 100 page views a day | 51 MB a year | 1.8 MB a year |
| 1 000 page views a day | 510 MB a year | 18 MB a year |
| 10 000 page views a day | 5.1 GB a year | 183 MB a year |
| 100 000 page views a day | 51 GB a year | 1.8 GB a year |

A 40 GB disk with 10 000 page views a day holds about **eight years** of Umami
+ PostgreSQL. On Sumimi it is **decades** — the disk stops being the thing
that ends your subscription.

**How much traffic will your box take?** That is a different measurement — it
is about memory, not disk — and it is in [how much traffic a 512 MB / 1 vCPU server can take](/blog/how-much-traffic/), with the numbers in the [memory and capacity](/memory/)
reference.

**And how do you check the marginal cost on your own data?** Take a small
dataset and a large one, plot the file size against the row count, and read
the slope. That is how the fixed overhead gets out of the way, and it is the
only way two stores' numbers are comparable. On Sumimi the file is right
there:

```bash
ls -la /var/lib/sumimi/sumimi/
# data.duckdb          ← the file that holds the site list and the settings
# data.duckdb.sites/   ← one file per site: the event data lives here,
#                        and this is the one you most likely want to look at
```

Those are the defaults: the instance directory is `sumimi/` (`SUMIMI_DIR` or `--dir`) and the
data file inside it is `data.duckdb`. If you named your file something else, the
directory is named after it.

Two files, two sizes, two row counts — that is the slope. And `sumimi compact` is the
command that tells you whether the file is bigger than its contents, which is
the other half of what "marginal cost" leaves out:

```bash
sumimi compact --db /var/lib/sumimi/sumimi/data.duckdb
# data.duckdb: 86.4 MB on the disk, 86.1 MB of data — nothing to gain
```

**"Nothing to gain"** means the file is tight: `sumimi compact` prints that when the dead
space is under 1 MB and under 5% of the file, and leaves it alone. The dead
blocks themselves are on the **per-site files**, which is where the write path
appends.

The [sort key](/blog/the-sort-key/) post is where the dead-space half of that is written up, and the [compression](/blog/duckdb-compression/)
post is where the per-column half is.

**Now: run `sumimi compact --db /var/lib/sumimi/sumimi/data.duckdb` on your own box, take the two file sizes against the two row
counts, and read the slope — that number is your own marginal cost, and it is
the one your next month of traffic has to pay.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
