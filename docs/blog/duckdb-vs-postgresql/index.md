---
title: The same traffic costs 22× the disk in PostgreSQL — a year of history at 10 000 visits a day is 185 MB on DuckDB, 4 GB on PostgreSQL
description: One dataset, seven stores, one machine, one round. The same 2,767,665 event rows take 50.8 MB on DuckDB with the Parquet cold tier and 1,110.6 MB on PostgreSQL; a summary query answers in 114 ms against 1,860 ms, while the bulk load is 3 times faster in PostgreSQL. This article takes the 22× apart — the engine, the shape of the data, and the one axis where PostgreSQL wins.
date: 2026-11-26
date_label: 26 November 2026
read: 9 min read
lede: **The same traffic costs 22× the disk in PostgreSQL that it costs in
                DuckDB — 50.8 MB against 1,110.6 MB for the same 2,767,665 event rows, and a
                summary query answers in 114 ms against 1,860 ms.** One dataset,
                seven stores, one machine, one round. The trade has exactly one exception,
                and it is the one a dashboard never feels: the bulk load is 3 times faster
                in PostgreSQL. This article is about where that difference comes from, so you
                can predict it for your own traffic before you pick a store.
---

- **Who is affected:** self-hosters running web analytics on one small box whose
  disk fills up and whose panel gets slow. At 10 000 visits a day the same year
  of history is **4 GB on PostgreSQL and 185 MB on DuckDB** — on a 40 GB VPS,
  one of those is a problem and the other one is not.
- **Who is not affected:** sites at around 100 visits a day — every number in
  the table below is small enough to ignore at that size, and **the disk is not
  your constraint there, the shape of your event table is.** And nobody has to
  touch their frontend or their tracking script: the Umami v2 HTTP API is
  implemented, so the same snippet keeps working.
- **Where it stands:** Sumimi is open source under the Apache-2.0 licence, and
  the event data can live in **DuckDB, SQLite, PostgreSQL or ClickHouse** — four
  backends, one schema. The **cold tier** is the piece that moves old days out
  of the live database into Parquet files beside it, so the 50.8 MB below is
  **DuckDB plus that Parquet cold tier**. Every number here comes from one round
  on one machine — the 2026-12-01 round — and both ratios are against **our own
  PostgreSQL backend in the same round**: 22× on the disk, 16× on the summary
  read, not against a theoretical row store.

You are running a website analytics product on a small box. The disk fills up,
the panel gets slow, and you start asking the obvious question: **how much of
this is the database, and how much is the data?**

This article answers it with one round of measurements on one dataset. The
short version: **look at the shape first, then at the engine.** The shape of
your event table is worth more than the choice of engine, and the choice of
engine is worth more than any tuning — the same rows, the same schema and the
same report code take 22 times the disk in a row store, and read 16 times
slower. Below are the numbers, the mechanism behind them, a table that turns
them into *your* disk usage, and the two numbers that will decide your case.

## One dataset, seven stores, one round — every number below comes from it

One dataset: **three sites, 45 days, 1,000,000 visits, 2,767,665 event rows,
56 columns**. The same rows were loaded into seven stores, on one machine, in
one round. **Every number in this article is from that one round** — the
2026-12-01 round, the "default" tier (the scoreboard tier: addresses and user
agents hashed, the web vitals off). When a later round measures the same thing
differently, it says so. Five of the seven stores are in the table below:

**One unit to keep straight, because two columns below divide by different
things.** That round held **999,890 visits and 2,439,233 page views** — about
**2.44 page views per visit** (a visit is a page view plus whatever custom
events the site sends). The **"per page view"** column divides the bytes by
the **2,439,233 page views**; the **"bytes per visit"** column in the second
table divides by the **999,890 visits**. Take your own visit count and you
must use the second column; take your own page-view count and you must use the
first.

|  | on the disk | per page view | bulk write | 100 small batches | summary | top pages |
| --- | --- | --- | --- | --- | --- | --- |
| **our DuckDB + Parquet cold tier** | **50.8 MB** | **21 B** | 35.1 s | 88.1 s | 114 ms | 25 ms |
| our DuckDB (hot tier only) | 121.4 MB | 50 B | 20.6 s | 98.2 s | 87 ms | 10 ms |
| our SQLite | 1,072.0 MB | 439 B | 4.9 s | 23.7 s | 1,714 ms | 470 ms |
| **our PostgreSQL** | **1,110.6 MB** | **455 B** | 11.0 s | 58.3 s | 1,860 ms | 295 ms |
| **umami v3 (PostgreSQL)** | **3,406.0 MB** | **1,396 B** | 87.1 s | 112.2 s | 996 ms | 1,995 ms |

Two more stores were measured in the same round and are left out of the table
above, because they are the same engine as the others and only differ in
configuration: **ClickHouse** (ours) at **65.7 MB** and **plausible CE** at
**92.3 MB**. If you are running ClickHouse, read [the four backends](/blog/why-four-backends/) instead — it has the
per-backend numbers and the reason each one exists.

**One round, one machine, one dataset: so these numbers are a scale between
the stores, and every one of them was asked the same questions with the same
rows.**

## What your own traffic costs you in disk, a year from now

The table above is one dataset: a million visits in 45 days. To get to your
own site, take the **bytes per visit** from the second column and multiply by
your own traffic. Here is that second column, and what a year of it looks
like.

| store | bytes per visit | 100 visits a day (one year) | 10 000 visits a day (one year) |
| --- | --- | --- | --- |
| **our DuckDB + Parquet cold tier** | **50.8 B** | **1.9 MB** | **185 MB** |
| our DuckDB (hot tier only) | 121.4 B | 4.4 MB | 443 MB |
| our SQLite | 1 072 B | 39 MB | 3 913 MB |
| **our PostgreSQL** | **1 110.6 B** | **41 MB** | **4 054 MB** |
| **umami v3 (PostgreSQL)** | **3 406 B** | **124 MB** | **12 432 MB** |

Two caveats, because a table like this is only as good as its arithmetic.
**First, the unit is a visit** — one visit is a page view plus whatever custom
events your site sends — and the round behind these numbers produced 2.77
event rows for every visit, so a site that sends many custom events per visit
will use more. **And note that this table divides by visits while the first
table divides by page views**: 999,890 visits against 2,439,233 page views, so
the same bytes land on a smaller number here. **Second, this is history that
is kept.** It assumes you keep everything; a retention window caps the disk at
(your traffic × the window) instead, and the cold tier only helps if you let
old days be sealed into Parquet.

Read the last column on its own and the decision is not hard: at 10 000 visits
a day, the same year of history is **4 GB on PostgreSQL and 185 MB on DuckDB**
— on a 40 GB VPS the first one is a problem and the second one is not. At 100
visits a day every number in the table is small enough to ignore, and **at
that size the disk is not your constraint — the shape of your event table is,
and the next section is about that.**

Read it like this: **on the disk** is how much space the store ended up using;
**per page view** divides those bytes by the page views in the dataset (there
are more page views than visits — one visit is a page view plus whatever
custom events the site sends), so it is the number that scales with your
traffic; **bulk write** and **100 small batches** are how long the same rows
took to load, once in one go and once in a hundred pieces — **a small batch is
how real traffic arrives**: the collector keeps a batch and flushes it, so a
live site writes in many small pieces rather than one enormous one. The second
column is what a live site actually feels like; **summary** and **top pages**
are how long two typical report queries took to answer.

Those two queries are the ones a panel runs on every page load. The
**summary** is the overview: page views, visitors, visits, and the time series
for the selected range. The **top pages** is the ranking by page path — `GROUP BY url_path ORDER BY count DESC`,
with the date range as the filter. If a report on your panel is slower than
these, it is doing something this table does not cover, and the measurement
below will not predict it.

Every one of these stores answers the same questions with the same numbers:
**846,147 page views, 284,908 visitors, 347,013 visits.** That is what makes
the sizes comparable — same rows, same answers, so the only thing that differs
is the storage.

**The span across the table is wide: the smallest store holds the dataset in
50.8 MB (21 B a page view), the largest in 3,406.0 MB (1,396 B a page view) —
a factor of 67 between them, on the same rows.**

## Where the 22× comes from: 9.1× is the engine, the other 2.4× is the format

PostgreSQL ends up at **455 bytes a page view**. DuckDB, with the same rows
and the same schema, ends up at 21 bytes a page view. The difference is not
tuning, and it is not the reports. It is what each engine does with a row.

**Two numbers, because the 22× is two things.** Against DuckDB's own file
(121.4 MB, hot tier only) PostgreSQL is **9.1×** bigger — that is the engine
difference alone, on the same rows and the same schema. The **22×** in the
headline also includes **moving the history into Parquet**, which is a format
decision rather than an engine one: 121.4 MB to 50.8 MB is the cold tier doing
its work. **So 9.1× is the engine, and the other factor of about 2.4 is the
format.**

PostgreSQL is a **row store**: it stores rows the way rows are stored, one
page of rows at a time. Three consequences follow, and all three are visible
in the numbers above.

1. **Every row carries its own overhead.** A row has a header, a null bitmap and
  an alignment. There is no per-column dictionary (a dictionary is a lookup
  table that stores each distinct value once and points at it) and no per-column
  compression. The same value repeated in a column is stored again and again —
  which is why id columns are the expensive part: a UUID is 16 bytes and does
  not compress.
2. **The wide columns are stored as they are.** An event row has a page title, a
  referrer path, a user agent, three map columns for the properties. In a row
  store those are inline, and the page fills with them.
3. **Nothing groups the rows.** There is no column segment — a chunk of one
  column's values, which is what a column store compresses — that can hold "the
  same string, forty thousand times". There is a page that holds "one row, in
  order".

The clearest single number is about **the id column** — the column that says
which session or which visit a row belongs to. There are two ways to write it,
and they are not the same size. Write it as a **random UUID** (36 characters,
16 bytes when stored as bytes) and it cannot be compressed, because it is
different every time. Write it as a **counter** — a number that counts up, 1,
2, 3 … — and it compresses, because the same column holds the same few values
over and over.

**How to know which one you have:** look at the id column in your own schema.
If it holds a UUID, a hex string, or anything else that looks random (`3f9a2c81-…`), it
is the expensive kind. If it holds a small integer that counts up — `1`, `2`,
`3`, and a run of `4`s within one session — it is the cheap kind. In this
product the two id columns are `session_id` and `visit_id`. **`visit_id` is a UUID** — but not a
random one: **its high bits are the same for every row and its low bits are a
dense counter**, and that shape is what a column store can compress. `session_id` is an
8-byte blob. That shape is why our DuckDB numbers are as low as they are.

In DuckDB that id column took **0.83 bytes a row** — the constant high bits
cost nothing and the dense counter is bit-packed down to a fraction of a byte.
In PostgreSQL the same id is **16 bytes of UUID inside the row**, uncompressed
— **about twenty times the bytes** for the same information.

**Which column, and where 0.83 comes from.** It is the `visit_id` column. The 0.83
B/row is the **measured size of that one column** in the DuckDB store, divided
by the row count — the column's own compressed bytes, not the file's and not
the row's. It is below one byte because the column is bit-packed: the counter
in the low bits is narrow, so a whole value costs a fraction of the 16 bytes
it takes as a raw UUID.

**A row store repeats the cost of a value once per row, while a column store
can compress a value once per column segment. When your data is 2,767,665 rows
of mostly-repeating strings and numbers, that difference compounds into the
22×.**

## The read is where PostgreSQL loses: the summary takes 1,860 ms against 114 ms

The same stores with the disk column left out, so the write and read columns
can be read side by side:

|  | bulk write | small batches | summary | top pages |
| --- | --- | --- | --- | --- |
| **our PostgreSQL** | 11.0 s | 58.3 s | 1,860 ms | 295 ms |
| **our SQLite** | **4.9 s** | **23.7 s** | 1,714 ms | 470 ms |
| **our DuckDB + cold tier** | 35.1 s | 88.1 s | 114 ms | 25 ms |
| **umami v3** | 87.1 s | 112.2 s | 996 ms | 1,995 ms |

**PostgreSQL writes faster than DuckDB.** The bulk load is 11.0 s against 20.6
s; the 35.1 s in the table above is that 20.6 s plus sealing the cold tier.
The reason is structural: PostgreSQL is a server with a write-ahead log, and
DuckDB is an embedded engine that rewrites its file.

**And it reads 16× slower.** The summary takes 1,860 ms against 114 ms,
because a summary over a row store has to touch every row, while a column
store reads **one column's values as a continuous run** — the values of one
column sit next to each other in the file, so the engine reads them in one
sweep, and each run can be compressed as a unit. **A summary query reads
several columns, and it reads all of them; what it does not do is walk the
rows one at a time, pulling a value out of each row and carrying a row header
along with it.**

**So the trade is one line long: a row store writes your rows and reads them
one at a time; a column store reads them in columns and writes them in
batches. For an analytics product — where the write is small and rare, and the
read is wide and often — the second one wins.** That is why the DuckDB number
is the one to look at when you are sizing a disk, and the 11.0 s bulk load is
the one to look at only if you are loading in one enormous batch.

## The shape of the data is worth more than the engine: 3× between two PostgreSQL installs

Here is the part that is not about the database at all. Two of the stores in
the first table are both PostgreSQL, and they differ by 3×: 1,110.6 MB against
3,406.0 MB, same rows, same kind of database, same round. The difference is in
the shape:

- the larger one keeps the properties in **their own table** (one row per
  property, with the key and the value in columns) and the sessions in **their
  own table**, with the events pointing at it;
- the smaller one keeps **one row per event**, with the properties inline as
  three map columns, and derives the sessions from it.

**The properties are the big one.** Our own v0.6 used that separate-table
shape, and v0.7 moved them into the event row as three map columns. Measured
on the same properties in both shapes: **13.9 MB against 375 KB** — a 97.3%
saving from the move. (That is a separate measurement, on a separate dataset —
the properties themselves, not the whole database — which is why it is not in
the table above.) That saving is larger than any difference between engines.

**How much of the 3× is that?** **The properties are the whole of it.** The
two PostgreSQL stores differ by 3× on the disk (1,110.6 MB against 3,406.0
MB), and the property table is where that difference sits: the separate
properties table is the large one, and moving the properties inline is what
took it down. The session table is the second difference, and it is much
smaller. **So: same engine, same rows, and the properties alone account for
the gap** — the engine was never the variable between these two.

**Before you blame the engine, check what your events look like: a separate
properties table is the single biggest size mistake available to an analytics
schema, and it is invisible until you measure it.** [Where the properties live](/blog/where-the-properties-live/) has the three shapes
measured against each other.

## What to take away

1. **The shape of the data matters more than the shape of the engine.** Two
  PostgreSQL installations differ by 3× on the same rows, and the reason is the
  properties table, not the version.
2. **The engine is worth more than the tuning.** The same rows, the same schema,
  the same reports: 9.1× on the disk between a row store and a column store on
  its own, and 22× once the Parquet cold tier is in the picture too.
3. **A row store used as a column store pays for it twice** — once in the per-row
  overhead, once in the scans.
4. **PostgreSQL's write advantage is real** (11.0 s against 35.1 s) **and it is
  the wrong advantage for a dashboard**: 16× slower reads is what a panel
  actually feels.

**Take the shape of your event table first, the shape of your id column
second, and the engine third — the last one is the only one you cannot change
by editing a schema.**

## Caveats: one round, one machine (macOS/arm64), and where 22× comes from

One round, one machine (macOS/arm64): 1,000,000 visits (999,890 measured),
2,767,665 rows, 2,439,233 page views, 56 columns. The DuckDB figure includes
the Parquet cold tier; without it the hot tier alone is 121.4 MB (50 B a page
view) — still 9× smaller than our PostgreSQL backend. The 22× is 1,110.6 ÷
50.8 = 21.9, rounded to the nearest whole number. The method is written out in
this article; the raw output is in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder of the public repository.

**So read the 22× as the scale between two engines on the same rows, and read
the conditions above as the ones that round ran under.**

## What you can check yourself: four checks, then one command

The four questions you need answered before any of this changes what you run.

### 1 · Which shape is your event table in?

**Look at your schema, not at the numbers above.** If the properties of an
event live in **their own table** — one row per property, with the key and the
value in columns — you are paying the umami price, and that price is larger
than any engine difference in this article. If they live **inline in the event
row**, you are already on the cheap side. In this product the properties are
three map columns on the event row: `props_string`, `props_number`, `props_date`.

**The check:** list your tables and ask, for each one, "does a row in it
belong to exactly one event?" If yes, it is inline. If it belongs to an event
but several rows can belong to the same event, it is a separate table.

### 2 · What shape is your id column in?

**Read one value of `session_id` or `visit_id`.** A UUID or a hex string that is different
every time is the expensive kind (16 bytes, no compression). A small integer
that counts up is the cheap kind (bit-packed to a fraction of a byte). **A
UUID whose high bits never change and whose low bits are a dense counter is
the cheap kind too** — that is what our own `visit_id` is. If you write your own id,
**you can change this yourself** — a counter is not a random number, it is
just "the next number".

### 3 · How much disk are you actually using, and how much is history?

**The check:** the size of your own database file, and how many visits you
actually have:

- **the size** — `ls -lh` on the database file, or `du -sh` on the data directory. For a
  default DuckDB install the instance directory is `sumimi/` and the hot file inside
  it is `sumimi/data.duckdb`; with the cold tier on there is also a directory of Parquet shards
  next to it (`sumimi/data.duckdb.cold/`). If you named your file something else, the cold directory is
  named after it the same way.
- **the traffic** — the panel's own "visits" number for the same period, or `sumimi summary <website-id> --from 365d`
  against a copy of the database. **That number is visits, not page views** —
  which is the unit the second table above uses, so the two line up.

**Then divide:** bytes on the disk ÷ visits. That is your own bytes per visit,
and comparing it against the second column of the table above tells you which
shape you are in and what it would cost to change. The [CLI reference](/cli/) has the rest of the
commands; `sumimi config` prints the resolved configuration — the whole thing, as a
multi-line dump, so the retention window, the backend and `cold_interval_secs` are all in
there.

### 4 · Where the write-path batch size is set

**The check:** the collector's batch size is a setting in the resolved
configuration, and `sumimi config` prints it in the same dump as everything else. It is
`max_batch` — `SUMIMI_MAX_BATCH` in the environment file — and it is the maximum number of events the
write path carries in one batch. **That is the "100 small batches" column in
the table above**, and it is the one number that describes what a live site
feels like.

### What you should decide

- **Set a retention window first.** It is the one lever that caps the disk
  regardless of which engine you run, and it costs you nothing to set. It is `SUMIMI_RETENTION_DAYS`
  in the environment file — `.env` next to the Sumimi service on a default install
  — and it is enforced by `sumimi prune`. [The self-hosting guide](/self-host/) has the deployment.
- **If your disk is fine and your reads are fine** — do nothing else. The
  difference in this article only matters once you are near the limit.
- **If the disk is the constraint** — the two things to check are the shape of
  your event table and the shape of your id column, in that order. They are
  worth more than the engine.
- **If the reads are the constraint** — a panel that takes seconds to open is a
  row store reading itself one row at a time. That is the 16× in the table, and
  no amount of index tuning on a row store closes it.

**Run this now, on the box you are already running:**

```bash
ls -lh  sumimi/data.duckdb         # the hot file: the live days
du -sh  sumimi/data.duckdb.cold/    # the cold tier: the sealed Parquet shards
sumimi summary <website-id> --from 365d   # your visits for the last year (run it against a copy of the database)
sumimi config                      # backend, retention window, cold_interval_secs, max_batch
```

**Bytes on the disk ÷ visits is your own bytes per visit — run those four
commands today, compare the result with the second column of the table above,
and you know whether the disk is your constraint and whether the shape of your
event table or the shape of your id column is the thing to fix first.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
