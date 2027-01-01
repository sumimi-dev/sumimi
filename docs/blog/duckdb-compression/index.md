---
title: DuckDB's own compression beat every method you can name on all 51 columns — the only lever left is your timestamp unit, worth 9.2% of the instance
description: Measured on 51 of the 56 columns of an event table: naming a DuckDB compression method never beat the engine's own choice, and on string columns the engine was 8× smaller than the only alternative you are allowed to write. The lever that works is the unit of your timestamps — TIMESTAMP_MS instead of TIMESTAMP saves 9.2% of the instance.
date: 2026-11-29
date_label: 29 November 2026
read: 9 min read
lede: **Naming a DuckDB compression method never beat the engine — on all
                51 columns where a comparison was possible.** On the string
                columns the engine's own automatic pick was
                **8× smaller than the only alternative you are allowed to
                write**, and on the timestamps and the UUIDs the best method you
                can name only tied it. The one lever that works is
                **the unit of your timestamps**: `TIMESTAMP_MS`
                instead of `TIMESTAMP` takes 9.2% off the instance, and no
                query got slower.
---

- **Who is affected:** you, if you are tuning the compression of a DuckDB event
  table, or if your timestamp column sits on the wrong unit. Two of the findings
  are yours whatever your schema is: **do not spend time tuning compression
  parameters, and do not truncate timestamps to save space** — truncating the
  values saves exactly nothing.
- **Who is not affected:** you, if your timestamps are already on milliseconds
  or your table is small; and nobody has to change a schema to obey the two
  prohibitions above. If the schema is not yours, the unit is not yours either —
  what is yours is how much history you keep, and that is a bigger lever than
  any number in this post.
- **Where it stands:** the measurements are done and reproducible — 51 of the 56
  columns of one event table with **2,767,665 rows**, on DuckDB 2.0.1 (macOS /
  arm64), with the numbers and the raw output in the [`benchmarks/duckdb-compression-2026-11-29`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks/duckdb-compression-2026-11-29) folder of the public
  repository. The last section has the one query that tells you which unit your
  own timestamps are on.

**This article is for two kinds of reader.** If you **run the product**, two
things in this post are yours and the rest is not: **do not spend time tuning
compression parameters, and do not truncate timestamps to save space** —
truncating the values saves exactly nothing. The lever that does work —
storing timestamps in milliseconds rather than microseconds — needs a schema
you do not own, so the [last section](#what-you-can-check-yourself) says how to find out which unit you are on, and
what to do about it if you cannot change it. If you **write the engine**, the
mechanism and the measurements are in the sections after this one.

## DuckDB 2.0 lets you name a compression method — on all 51 columns, naming one never won

DuckDB 2.0 added a per-column compression clause. The syntax is inviting:

```sql
CREATE TABLE t (c VARCHAR USING COMPRESSION zstd);
```

It reads like the handle you need when a table is too big. The measurements
below say something less convenient: on every column where a choice was
possible, the engine's own automatic pick was better than anything you could
name.

The dataset is one event table — **56 columns** of strings (paths, titles,
referrers), UUIDs, timestamps, a handful of doubles and some maps — with
**2,767,665 rows**, on one machine running DuckDB 2.0.1 (macOS / arm64). Of
the 56 columns, **51 can take more than one writable method**, so those 51 are
the ones a comparison can cover.

### What "the baseline" means here

Every measurement below is compared against **the engine's own automatic
choice** — the compression it picks when you write `USING COMPRESSION` not at all. That is
what you get for free, and what you would have shipped anyway.

So the question these numbers answer is not "is zstd small". It is **"does
naming a method ever beat what the engine would have picked?"** For 51
columns, the answer was no, every time.

**The syntax is real and the knob is not: on all 51 columns where a comparison
was possible, the engine's own pick was the best one available.**

## The engine's own choice was 8× smaller on string columns and equal everywhere else

Each column was written into its own file, once per writable method, and the
bytes each method produced were measured. The table below shows **8
representative columns of the 51**; the complete 51-column table is in the [`benchmarks/duckdb-compression-2026-11-29`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks/duckdb-compression-2026-11-29)
folder of the public repository.

| column | the engine's own choice (B/row) | the best you can name (B/row) | the gap |
| --- | --- | --- | --- |
| `browser` (VARCHAR) | **0.85** | zstd 6.82 | 8.0× |
| `country` (VARCHAR) | **0.85** | zstd 6.82 | 8.0× |
| `url_path` (VARCHAR) | **0.95** | zstd 6.82 | 7.2× |
| `session_id` (BLOB) | **4.93** | zstd 9.00 | 1.8× |
| `created_at` (TIMESTAMP) | **3.98** | bitpacking 3.98 | even |
| `session_start` (TIMESTAMP) | **4.74** | bitpacking 4.74 | even |
| `visit_id` (UUID) | **3.03** | bitpacking 3.03 | even |
| `event_id` (UUID) | **1.89** | bitpacking 1.89 | even |

Read the two middle columns as one comparison: the left is what you get for
free, the right is the best any method you are allowed to name can do, and
both are bytes per row. On the string columns the engine's automatic pick is
**8× smaller** than the only alternative you are allowed to write; on the
timestamps and the UUIDs the best method you can name only ties it.

**On those four rows, naming the best method only ties the engine — because
the engine is already using it.** The "best you can name" for a timestamp or a
UUID is `bitpacking`, and the engine's own choice on those columns is bit-packing too.
So there is no gap to close: pointing at it buys you exactly what you already
have. On the string columns the best you can name is `zstd`, and the engine's own
choice is `DICT_FSST` — a method you cannot write by hand at all.

**The explicit method never won once** — not on any of the 51. And `zstd_min_string_length = 0` changes
not one byte: when you force zstd, that threshold is not even looked at.

**So the per-column compression knob is not a knob.** It can only make things
worse, or do nothing. The choice is the engine's, and it is a good one.

**"But my `session_id` is VARCHAR, not BLOB — does the conclusion still hold?"** Yes,
and for a slightly better reason than the one in the table. `VARCHAR` and `BLOB` are
given **the same two writable methods** — `uncompressed` and `zstd` — so they are on the
same menu and the same comparison applies: the engine's automatic pick beats
the only alternative you are allowed to write. The one number that differs is
the size: the `session_id` column measured here was a BLOB at 4.93 B/row with a 1.8×
gap, because a 16-byte identifier compresses less well than a short string
does. A VARCHAR column of the same values lands closer to the `browser` and `country` rows
— a bigger gap, not a different conclusion. **The conclusion is about the
knob, not about the column type: you cannot name a method that beats the
engine.**

**On 51 of the 51 columns the explicit method never won, so there is no
compression setting to find and no gap to close.**

## The menu you can actually write is shorter than the syntax suggests — that is why the knob could never have worked

The reason is the menu. The syntax is there; the accepted list of methods the
engine will actually write is short:

| type | the methods the engine will **write** |
| --- | --- |
| `VARCHAR` / `BLOB` | `uncompressed` · `zstd` — **only these two** |
| `TIMESTAMP` / `UUID` / `BIGINT` / `INTEGER` | `uncompressed` · `constant` · `rle` · `bitpacking` |
| `DOUBLE` / `FLOAT` | `uncompressed` · `constant` · `rle` · `alp` · `alprd` |

`dictionary`, `fsst`, `chimp` and `patas` are refused with *"deprecated and only has decompress
support"* — they can be read, not written. And **`DICT_FSST`, the automatic choice you
see in the documentation, cannot be written by hand at all**: the engine picks
it, you cannot ask for it.

That last point is worth sitting with, because it explains the result: the
method the engine reaches for on your behalf is not on the menu you are given.

**You are given a menu of two on strings, and the method the engine actually
picks is not on it — which is why naming a method never won.**

## The lever that does work is the unit of your timestamps, not the values inside them

DuckDB's timestamp columns are **bit-packed**, and the width of a segment is
**the range of values inside it**. That is the whole mechanism, and it has two
consequences you can act on.

**One detail worth being precise about: the width is computed segment by
segment, not for the whole column.** A segment is a chunk of a row group's
values, and **each segment gets its own width from the range of the values
inside that segment**. The ranges are small: a row group holds on the order of
122,000 rows, and on this traffic one segment covers a few minutes of
wall-clock time. A few minutes of microseconds is about 10⁸ microseconds —
roughly 27 bits — and a few minutes of milliseconds is about 10⁵ milliseconds
— roughly 17 bits. That is where the 31.8 bits and 21.2 bits in the table
below come from, and it is why the width is not a property of the column but
of the data inside each segment.

**The unit is the lever.** A millisecond spans a thousand times less range
than a microsecond, so a column stored in milliseconds needs ten whole bits
less per value.

**The values are not.** Truncating the values inside the column does not
shrink the range, so it saves nothing at all.

Both are visible in one table. The rows are the same 2,767,665 rows; only the
shape of the column changes.

| column | shape | B/row | the bits |
| --- | --- | --- | --- |
| `created_at` | `TIMESTAMP` (microseconds) | 3.98 | 31.8 |
| `created_at` | **`TIMESTAMP_MS`** | **2.65** | **21.2** |
| `created_at` | `TIMESTAMP_S` | 1.14 | 9.1 |
| `created_at` | `TIMESTAMP`, values truncated to ms | 3.98 | 31.8 |
| `created_at` | `TIMESTAMP`, values truncated to s | 3.98 | 31.8 |
| `session_start` | `TIMESTAMP` (microseconds) | 4.74 | 37.9 |
| `session_start` | **`TIMESTAMP_MS`** | **3.13** | **25.0** |
| `session_start` | `TIMESTAMP_S` | 2.37 | 18.9 |

Two comparisons live in that table. Rows one and four say that **the values do
not matter**: truncate them to milliseconds or to seconds and the column is
still 3.98 B/row, because the width follows the range and truncating does not
shrink the range. Rows one and two say that **the unit does matter**: `TIMESTAMP_MS` is
2.65 B/row, ten whole bits narrower, because a millisecond spans a thousand
times less range than a microsecond.

`TIMESTAMP_S` is smaller still — 9.1 bits — but it throws the milliseconds away. If
millisecond resolution is what you promised your users, **`TIMESTAMP_MS` is the shape
that fits that promise**.

**Change the unit, not the values: `TIMESTAMP_MS` is 2.65 B/row against 3.98 B/row for
`TIMESTAMP`, and truncating the values saves nothing at all.**

## One unit of change saved 9.2% of the instance and made no query slower

The same traffic, the same write path, one change of unit:

| the shape of the timestamp column | on the disk | really used | dead blocks |
| --- | --- | --- | --- |
| `TIMESTAMP` (microseconds) | 119.8 MB | 93.6 MB | 26.3 MB |
| **`TIMESTAMP_MS`** (milliseconds) | **108.8 MB** | **84.9 MB** | 23.9 MB |

**On the disk** is the size of the file. **Really used** is that figure with
the dead blocks taken out — dead blocks being the space inside the file that
was written once and is no longer occupied by data. **Two percentages, two
denominators:** on the file size, 119.8 MB to 108.8 MB is **11.0 MB less,
−9.2%**; on the data only, 93.6 MB to 84.9 MB is **8.7 MB less, −9.3%**. The
9.2% is the figure that includes the dead blocks, and it is the one that
matters for the disk you buy. And the queries did not get slower — summary
67/70 ms against 66/62 ms, pages 7/7 against 7/6, sessions 25/24 against
24/22, all inside this machine's noise.

The dead blocks in that table are on the **per-site files** — the ones the
write path appends to. The main file holds only the site list and the
bookkeeping, and it is barely written at all.

So: pick the unit before you pick the codec, and pick the unit your users
actually asked for.

**Pick the unit before you pick the codec: the unit is worth 9.2% of the
instance, and no query got slower for it.**

## The correction: DuckDB timestamps are not fixed-width 8 bytes

A claim that used to circulate in this project was: *"DuckDB's timestamp
columns are fixed-width 8 bytes, so truncating to seconds does not change the
width."*

**That is not true for DuckDB.** The columns are bit-packed, the width is the
range, and the unit is the lever — which is why the table above shows the
width changing with the unit and not with the values. The claim is true for
PostgreSQL and SQLite, which are fixed-width.

The mistake had a mechanism worth naming, because it is easy to repeat: the
fixed-width behaviour known from PostgreSQL and SQLite was carried over to
DuckDB without first asking how DuckDB stores the column. **Before you reason
about a column's size, find out how that particular engine stores it.**

A promise of millisecond resolution is unaffected: `TIMESTAMP_MS` *is* milliseconds. What
changes is how it is stored — and it happens to line up with ClickHouse's `DateTime64(3)`.

**The fixed-width rule from PostgreSQL and SQLite does not carry over to
DuckDB — find out how the engine stores the column before you reason about its
size.**

## Three things to do about it

1. **Do not fight the engine's compression choice.** On 51 of the 51 columns
  where a comparison was possible it was the best available, and on a string
  column it was 8× better than the only alternative you are allowed to write.
2. **If your timestamps are big, change the unit, not the values.** Truncating
  the values buys exactly nothing; `TIMESTAMP_MS` against `TIMESTAMP` buys about a third of the
  column, and 9.2% of the whole instance.
3. **Check what the engine will actually write before you design around the
  syntax.** In 2.0 the methods `dictionary`, `fsst`, `chimp` and `patas` are read-only, and `DICT_FSST` —
  the choice you see in the docs — cannot be written by hand at all.

**Do not tune the codec, change the unit instead, and read the writable method
list before you design around the syntax.**

## What you can still control: how much history you keep

**What you can still control is how much history you keep**, and that is a
bigger lever than any of the numbers in this post. The retention setting is in
the [memory and capacity](/memory/) reference; the cost per page view is in the table below:

| your traffic | Umami + PostgreSQL | Sumimi, DuckDB only | Sumimi, cold tier on |
| --- | --- | --- | --- |
| 100 page views a day | 51 MB a year | 1.8 MB a year | 0.77 MB a year |
| 10 000 page views a day | 5.1 GB a year | 183 MB a year | 77 MB a year |

**The unit is the page view, not the visit.** Our dataset was 999,890 visits
and 2,439,233 page views — 2.44 page views to a visit — so these per-page-view
figures are what you multiply your own page views by. The Umami column is the
whole-database figure: 3 406.0 MB for 2,439,233 page views, which is 1 396
bytes each.

Which is another way of saying what the timestamp unit is worth: **9.2%** of
the instance. The difference between 21 bytes per page view and 50 is a bigger
lever than the codec, and it is also the one that does not need you to change
a schema.

**Two more levers are in the other articles.** How much disk the row order
saves is in [the sort key](/blog/the-sort-key/); where the event properties live — and that is usually the
bigger part of an event table — is in [where the properties live](/blog/where-the-properties-live/).

**How much history you keep is a bigger lever than any number in this post: 21
bytes per page view against 50, and it needs no schema change.**

## What these numbers do and do not cover

- **One dataset, one machine**: 2,767,665 rows · 56 columns · 999,890 visits ·
  2,439,233 page views · DuckDB 2.0.1 (macOS / arm64).
- Only the writable methods were measured. The read-only ones were not, because
  they cannot be written.
- The numbers and the raw output are in the [`benchmarks/duckdb-compression-2026-11-29`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks/duckdb-compression-2026-11-29) folder of the public repository.

**One dataset, one machine, one engine version — and the read-only methods
could not be measured because they cannot be written.**

## Start now: one query tells you which unit your timestamps are on

**Which unit are my timestamps on?** That is the one thing worth looking at,
because it is the only lever in this post that changes anything. It is one
query against your own file — and note which file: the events are **not** in
the main file. The main file (`sumimi/data.duckdb`) holds only the site list and the
bookkeeping; the event rows live in one file per site, under `sumimi/data.duckdb.sites/`. Pick one and
run the query against it:

**Replace the table name with your own event table's name.** The query below
asks about `website_event`; if your event table is called something else, put that name in
the `table_name` clause instead.

```bash
ls /var/lib/sumimi/sumimi/data.duckdb.sites/
# s_<site>_<hash>.duckdb

duckdb /var/lib/sumimi/sumimi/data.duckdb.sites/s_<site>_<hash>.duckdb
# D SELECT column_name, data_type FROM information_schema.columns
#   WHERE table_name = 'website_event' AND column_name = 'created_at';
#   created_at  TIMESTAMP
```

**`TIMESTAMP` means microseconds** — DuckDB's default timestamp type, and what
Sumimi's schema uses. `TIMESTAMP_MS` is the millisecond type, and it is about a third
smaller for that column. The type name in `information_schema` is the unit: one query tells you
which side of that line you are on.

**And if you run a product you cannot change the schema?** Then the honest
answer is that this lever is not yours, and the two things that *are* yours
still hold. In particular: **if you run Sumimi, the timestamp column is
already on the worst of the three tiers** — it is `TIMESTAMP`, microseconds — **and
there is no setting in Sumimi that changes it.** What is useful to you in this
article is the two prohibitions below, not the unit change.

- **Do not spend time on compression parameters.** The measurement is
  unambiguous: the engine's own choice was the best on every column where a
  choice was possible. There is no setting to find.
- **Do not truncate timestamps.** It saves exactly nothing, and it costs you the
  precision your users were promised.

**Start now: run that one query against one of your per-site files and read
the unit out of the type name — one command, and it tells you whether the only
lever in this post is yours to pull.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
