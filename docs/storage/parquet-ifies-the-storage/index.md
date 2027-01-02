---
title: The storage problem can be solved by Parquet-ifying it
description: A row store writes fast and reads slowly; a column store writes slowly and reads fast. The hot data is temporary — the hot days stay in a row store.
og_description: A row store writes fast and reads slowly; a column store writes slowly and reads fast. The hot data is temporary — so the hot days can stay in a row store, the history can be Parquet, and the queries can run in the columnar engine over both.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: SQLite writes 3.2–4.2× faster than DuckDB and holds six times less memory. That is how we found out that **the storage problem can be solved by Parquet-ifying it** — the experiment we did not ship is where the cold tier came from.
heading: The storage problem can be solved by Parquet-ifying it
nav: Parquet-ifying the storage
article: post-body
---

## The principle

A row store writes fast and reads slowly; a column store writes slowly and
reads fast. But **the space the hot data takes is temporary** — the **hot
tier** only holds the last few days before they are moved away.

**The hot tier** is the recent days, in one DuckDB file per site — the first
place a query looks. **The cold tier** is the older days, written out as
**Parquet shards** beside it: one Parquet file per site per day, written
once and never rewritten. Parquet is a standard columnar file format, so
DuckDB, Spark, Polars and pandas can all open a shard.

So the two can be combined: **the hot days in a row store** (fast writes,
cheap transactions), **the history in Parquet** (compressed hard, a standard
format), and **the queries in the columnar engine**, over both.

## The number

We built that mode as an experiment and the numbers were good: **SQLite
writes 3.2–4.2× faster than DuckDB**, it holds **six times less memory**
under load, and the history read in **0.03 s** — 52.9 MB of Parquet on the
disk, read by DuckDB.

The write path is where the win is: SQLite's write is a WAL append (5.3 µs a
row against DuckDB's 19.6 µs), because the checkpoint — the moment the rows
are compressed into columnar row groups — has moved off the write path into a
batch job.

## Where it lands in the product

The mode itself was not shipped: the checkpoint has to be chosen carefully,
and SQLite's shortcomings are too obvious for hot data and for custom queries
— indexes cover the regular queries, but a custom query is very hard to
accelerate with indexes, and **its reads are 15× slower** (the overview
panel — the one that shows page views, visitors and the time series: 1,714 ms
against DuckDB's 114 ms). **The regular queries are covered by the indexes
and do not have that gap** — the 15× is the price of the custom ones.

What we kept from it was the idea: **the storage can be Parquet-ified** —
which just means **the history is kept as Parquet files instead of as rows
inside the engine's own format**. That became the cold tier: the same Parquet
shards, written by the product itself and read in place.

**The cold tier is on by default.** It is a background job on its own clock:
every hour the days that are due are sealed into shards and the rows leave the
hot tier, so the disk holds your traffic at the smaller size without you
asking for it. The rows it moves are the ones older than `SUMIMI_COLD_GRACE_DAYS` days (default 2).
Set `SUMIMI_COLD_INTERVAL_SECS` to `0` and it never runs.

## What this means for you

**Which one you are on** is one question: does your instance directory hold
a `.cold` directory? If it does not, your history is all in the hot tier and you
are paying 50 B a page view; if it does, the days older than the grace period
are in Parquet.

- **To look:** list your instance directory. The `.duckdb` files are the hot tier;
  the directory beside them with `.cold` on the end holds the shards — inside it a
  level for the schema version, then one directory per site, then one `part=<day>`
  directory per day.
- **To open a shard yourself:** yes — a shard is an ordinary Parquet file, and
  `duckdb` reads it directly, as does any other tool that reads Parquet.
- **To decide:** keep the cold tier on when the disk, not the CPU, is what
  limits you — the knob is the grace period (`SUMIMI_COLD_GRACE_DAYS`, two days by default), not on
  or off; `SUMIMI_COLD_INTERVAL_SECS=0` stops it entirely. The cost is that the reports read two places at
  once: the overview panel went from 55 ms to 80 ms in the measurement on the
  [home page](../../). If your history is small enough to fit, leave it off and keep the simpler
  shape.

## Where the full experiment is

The three numbers, the mechanism and the two reasons it was dropped are in
[SQLite writes 3.2–4.2× faster than DuckDB but reads 15× slower — your read/write ratio says which side to fix](../../blog/sumimi-lite/). This page states the rule and where the cold tier came from; the
experiment there shows every knob we turned.

Six principles. The previous one is [append-only data is where the column store wins](../append-only-is-the-dividend/); the next one is [the unit of a timestamp is the lever](../the-unit-is-the-lever/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
