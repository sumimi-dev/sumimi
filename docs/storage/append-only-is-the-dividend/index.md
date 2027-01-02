---
title: Append-only data is where the column store wins
description: In a row store every row carries its own overhead and a repeated value is stored again and again. In a column store the repetition is what the compressor eats.
og_description: In a row store every row carries its own overhead and a repeated value is stored again and again. In a column store the repetition is what the compressor eats — and event data is append-only.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: For the same rows, our PostgreSQL backend is **larger than our DuckDB one**: 1,110.6 MB against 50.8 MB with the cold tier on, and 121.4 MB with only the hot tier. The reason is not a missing feature: event data is **append-only**, and only a column store can exploit that.
heading: Append-only data is where the column store wins
nav: Append-only data is where the column store wins
article: post-body
---

## The principle

In a row store, every row carries its own overhead — a header, a null bitmap,
alignment — and a value that repeats in a column is stored again and again. A
**header** is the few bytes at the front of each row that say how the row is
laid out: how long it is, which columns are present. The null bitmap says
which columns have no value. Alignment pads the row so the next one starts on
a round boundary. In a column store, the repetition is exactly what the
compressor is built to take.

That advantage only exists for data that is **append-only**. An event table
never updates a row and never deletes one (the cold tier takes the old ones
away wholesale). So the shape of our data is the shape a column store is built
for.

## The number

The same rows — **2,767,665 event rows over 1,000,000 visits**, one machine,
one round — written to four backends. The second column is the whole file on
the disk; the third is what one page view costs. Read the first column: the
column store and the row store are not close.

| The backend | On the disk | Per page view |
| --- | --- | --- |
| **DuckDB + cold tier** | **50.8 MB** | **21 B** |
| *(this row has the cold tier on; the others do not)* |  |  |
| ClickHouse | 65.7 MB | 27 B |
| PostgreSQL | 1,110.6 MB | 455 B |
| umami v3 (PostgreSQL) | 3,406.0 MB | 1,396 B |

**Read the first row with the rest of the table in mind:** that row has the
**cold tier on** — the older days written out as Parquet shards — while the
other rows do not. DuckDB on its own, with only the hot tier, takes 121.4 MB
and 50 B a page view. So the row above is the best case, not the like-for-like
one.

**The unit is a page view, and the visits are not the same thing.** Those
1,000,000 visits carried **2,439,233 page views** — about 2.44 each.
Multiply your own page views by the third column; multiplying by your visits
instead overstates the disk by that same factor.

Same rows, same machine, one round. **Our data does not use what a
general-purpose engine is for** — and we are simply paying for the
flexibility we do not use.

## Where it lands in the product

The event table is append-only by design: a row is written once and never
touched again. When it leaves the hot tier it does not get updated or deleted
either — it is moved wholesale into the cold tier's Parquet shards, which are
append-only files by format. That is why the whole tiering story is safe to
build on a column store: **nothing in the product ever needs a row update**.

## What if you do have rows that change?

Some data does change — a page's view counter that is rewritten every day, for
instance. Two answers, and the second is the one the product takes:

- **Keep the changing value out of the event table.** An event table holds
  what happened; a counter is not an event, it is a current state. A product
  that needs both normally keeps the events append-only and holds the state
  somewhere else.
- **Or accept that the row store's advantage is gone for that table.** The
  rule is not "column stores are better" — it is "a column store wins on data it
  never has to rewrite". A table you update every hour is a table where the row
  store's overhead is buying you something.

Sumimi's answer is the first one: the event tables are append-only and
anything that needs a current value is computed from them or kept outside
them.

## What this means for you

**The test is one question:** does your data ever get updated or deleted? If
not, a column store is the right shape and the saving is real. If part of it
does, keep that part out of the event rows — you keep the 50 B a page view
that the hot tier costs, and you lose nothing.

- **To look:** `sumimi events --db <path> <site>` prints the raw event rows — the shape the whole saving
  depends on.
- **To check the size:** the site file on disk, next to your database, holds
  the hot tier. Its size divided by your page views is your own "bytes a page
  view" — the number in this table, measured on your data instead of ours.
- **To decide:** if you are writing your own events into Sumimi's tables,
  write them and never touch them. The moment you start updating rows, you are
  paying a row store's bill for a column store's file.

## Where the full experiment is

The comparison, including the write times that PostgreSQL wins, is in [The same traffic costs 22× the disk in PostgreSQL — a year of history at 10 000 visits a day is 185 MB on DuckDB, 4 GB on PostgreSQL](../../blog/duckdb-vs-postgresql/).
This page states the rule and the size gap; the experiment there shows the
round, the dataset and the read times.

Six principles. The previous one is [the shape is written once](../the-shape-is-written-once/); the next one is [the storage problem can be solved by Parquet-ifying it](../parquet-ifies-the-storage/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
