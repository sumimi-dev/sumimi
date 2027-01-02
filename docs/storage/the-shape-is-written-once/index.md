---
title: The shape is written once
description: The schema, the write path, the read path, the migration and the cold tier are written once; each engine contributes one line — how it spells a column.
og_description: The schema, the write path, the read path, the migration and the cold tier are written once; each engine contributes one line — how it spells a column.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: The same rows must live in DuckDB, SQLite, PostgreSQL and ClickHouse, and the reports must give the same answers on all four. That works because **the shape is written once** and each engine fills in one line of it.
heading: The shape is written once
nav: The shape is written once
article: post-body
---

## Who this page is for

**If you run the default backend — DuckDB — this page is mostly not for
you.** The one part that is worth your time is [Where it lands in the product](#where-it-lands), which explains what
changes if you ever move to another engine. The rest matters if you are
choosing a backend, or if you are reading the code.

## The principle

The schema, the write path, the read path, the migration and the cold tier are
written **once**, in the open-source edition. Each engine contributes one
thing: **how that engine spells a column**.

## The three property columns

The example that makes this concrete is the property columns. **A property**
is a custom key and value on an event — the plan a visitor is on, the price of
the thing they looked at. The shape keeps **three columns**, one per kind of
value: `props_string` for text, `props_number` for numbers, `props_date` for dates. Each one is a **map** —
key-value pairs inside a single column.

So "one shape, four spellings" means: these three columns are three columns on
every engine, and each engine writes them its own way. Not three columns times
four engines — three columns, four spellings.

## The number

The table below is that one contribution, per engine. The third column is the
engine version the spelling was measured against, because the spellings move
with the versions.

| The engine | The three property columns | The engine version |
| --- | --- | --- |
| DuckDB | `MAP(VARCHAR, …)` | 2.0 |
| SQLite | `TEXT` (a JSON object) | 3.50.2 |
| PostgreSQL | `JSONB` | 15.20 |
| ClickHouse | `Map(String, …) CODEC(ZSTD(3))` | 26.12 |

One column, one line per engine. The types are the same on every one of them —
`MAP`, `TEXT`, `JSONB` and `Map(String, …)` are four spellings of one shape.

Two of those spellings need a word each. **`TEXT`** in SQLite holds the map as
a JSON object written out as text, because SQLite has no map type. **`CODEC(ZSTD(3))`**
in ClickHouse is the compression codec for that column: **ZSTD** is the
compression, and **the 3 is its level** — a level from 1 to 9, where a
higher level compresses harder and costs more CPU. It is not part of the type;
it is that column's compression setting. It is also worth 4.2× on that
column's size: with ClickHouse's default codec the same column takes 2,355,659
B instead of 559,022 B.

**The same batch of data gives the same batch of rows on all four engines**
— the **conformance tests** prove it, row by row. A conformance test here
means one suite of reports run against a backend with the same data, and the
answers compared line by line with **the truth** — a truth the dataset
computes for itself in plain Rust. **The backends are not compared with each
other**: a test that only compares two of them proves they agree, and both
could be wrong in the same way. And because the shape is shared, **moving a
customer from DuckDB to ClickHouse is a change of backend, not a rewrite**:
the same schema, the same reports, the same numbers.

**The same query, though, is not necessarily as fast on all four** — the
rows can be the same while the time to get them differs. PostgreSQL's `JSONB` is
the example: the same answer, a different price to get it.

## Where it lands in the product {#where-it-lands}

One shape has to serve four engines, so it cannot be the richest shape any of
them could hold. PostgreSQL's property columns are `JSONB`, and `JSONB` drops the
value's type and cannot use its index to compare values — **that is
PostgreSQL's price**, and it is written down rather than hidden.

## What this means for you

If you run the default backend, the one thing to remember is that sentence
above: **the same product on a different backend can give the same numbers
and still lose a query capability.** The numbers do not change; what changes
is what you can ask.

- **To look:** `sumimi config` prints the resolved configuration, including the backend
  you are on. The default is `duckdb`. **The output is one big Rust debug dump**,
  not a few tidy lines — read the field you want out of it.
- **To decide:** stay on DuckDB unless you have a reason. PostgreSQL is the
  shared one — several instances writing into the same database — and ClickHouse
  is the one for tens of millions of rows. SQLite is an ordinary file that many
  readers can open at once. The comparison is in [Same rows, four databases: DuckDB needs 21.9× less disk than PostgreSQL](../../blog/why-four-backends/).
- **What you would check before moving:** whether any report you rely on
  filters by a property value. If one does, that is the query PostgreSQL's `JSONB`
  handles worse.

## Where the full experiment is

The four backends side by side, with what each one costs, are in [Same rows, four databases: DuckDB needs 21.9× less disk than PostgreSQL](../../blog/why-four-backends/). This
page states the shape and the price of sharing it; the experiment there shows
the round every number came out of.

Six principles. The previous one is [the storage does not bend to the analysis demands](../the-storage-does-not-bend/); the next one is [append-only data is where the column store wins](../append-only-is-the-dividend/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
