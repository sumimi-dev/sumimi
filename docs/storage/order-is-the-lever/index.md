---
title: Order is the lever on compression
description: Related rows pack together: a column store's dictionary and run-length encoding reward them — and a sort key is the cheapest thing to change.
og_description: Related rows pack together: a column store's dictionary and run-length encoding reward the rows that belong together — and a sort key is the cheapest thing in a database to change.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: The compression of a column store is decided by **what sits next to what**. That is why the order of the rows is a design decision, not an accident of the write path.
heading: Order is the lever on compression
nav: Order is the lever on compression
article: post-body
---

## The principle

A column store compresses a column by looking at the values it holds. Three of
the ways it does that are worth naming, because the whole page turns on which
of them you are talking about:

- **A dictionary** — the column's distinct values are listed once, and every
  row then holds a small number instead of the value.
- **Bit-packing** — the values are stored as bits, using only as many bits as
  the range of the values needs.
- **A run-length encoding** — a stretch of identical values is stored as "this
  value, this many times".

Two of them reward **values that are alike sitting close together** — the
dictionary and the run-length encoding. **Bit-packing does not**: its width
is decided by the range of the values *inside one segment*, and that is a
different thing from adjacency (see [the unit of a timestamp is the lever](../the-unit-is-the-lever/)). So the same key in DuckDB keeps only
the run-length gain.

So **the key is the cheapest thing in a database to change**. No other
design decision gives that much for so little.

## The number

The same rows in the same columns, only the key changed: **19.1 → 17.5 bytes
a row** (−8.5%), and the visits went from 24.0% to **99.9%** sitting in one
piece. Two figures, and they are not the same figure: **17.5** is what the
**row** costs once the key is right, and **8.5%** is how much the
**whole shard** shrank as a result.

**A visit in one piece** means this: the rows belonging to one visit sit
next to each other in the file, so reading one visit reads one contiguous
stretch. It is a property of the file's layout, not of the data — and it is
the number that moved.

The same order, applied to DuckDB's *own* storage, is worth **1.6%** —
because its dictionaries and bit-packing do not reward adjacency, and only the
run-length encodings do. So the lesson is format-specific: **in Parquet the
sort key is worth about 8%; in DuckDB's native files it is worth about
1.6%**.

Read that last sentence first if you are skimming: **the same lever is worth
five times as much in one file format as in the other**, and the format is
the thing you can check.

## Where it lands in the product

A **Parquet shard** is one Parquet file in the **cold tier** — the older
days, written out beside your DuckDB file, one shard per site per day, written
once and never rewritten. On your machine it is a file under `<your database path>.cold/`; Parquet is a
standard columnar file format, so DuckDB, Spark, Polars or pandas can all read
it.

The cold tier's shards are written by `(day, visit_id, event_id)`: the day first (it is a fixed number
of seconds, so partitions and filters like it), then the visit (it groups one
visit's rows), then the event (it orders them inside the visit). A test guards
it.

If your history lives in Parquet, this is the lever to reach for first: one
clause in the write, no migration, no change to the query layer. If it lives
in a column store's own files, the same key buys you a fraction of that.

## What this means for you

**Which of the two you have** is one question: does your history live in
Parquet files, or in the engine's own files? The **hot tier** is the recent
days in one DuckDB file per site — that is the engine's own storage, where the
lever is worth 1.6%. The **cold tier** is the Parquet shards, where it is
worth 8.5%.

- **To look:** list your instance directory — the DuckDB files are the ones
  ending in `.duckdb`, and the cold tier is the directory beside them with `.cold` on the
  end. If that directory exists and is not empty, your history is in Parquet.
- **To check the order of a shard:** open it with any Parquet reader and look
  at the first columns' values — if the day column is already sorted, the shard
  is already written in the order that pays.
- **To decide:** if your history is in Parquet and you write it yourself, add
  the sort key to the write — it is the cheapest change available and it is
  worth about 8%. If your history is in a DuckDB file, do not bother: the same
  key is worth 1.6%.

## Where the full experiment is

The complete measurement is in [One clause shrinks Parquet history by 8.5% — in DuckDB's own file the same key is worth 1.6%](../../blog/the-sort-key/): the row that lost, the control that holds
everything else fixed, the per-column table, and the part we did not expect.
This page states the rule and the number; the experiment there shows how it
was measured.

Six principles. The previous one is [the unit of a timestamp is the lever](../the-unit-is-the-lever/); the next one is [the storage does not bend to the analysis demands](../the-storage-does-not-bend/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
