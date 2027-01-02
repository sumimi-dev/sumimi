---
title: One clause shrinks Parquet history by 8.5% — the same key is worth 1.6% in DuckDB's own file
description: One clause in CREATE TABLE shrinks a Parquet shard by 8.5%, but 1.6% in DuckDB's own file. Measured on 2,767,665 rows, with the commands to tell them apart.
nav: The sort key
date: 2026-12-04
date_label: 4 December 2026
read: 12 min read
lede: **A sort key is the cheapest thing in a database to change** — it is one clause in
                `CREATE TABLE`, not a migration. On the same rows it is worth **8.5% of a Parquet
                shard** (one file in the Parquet format) and **1.6% of a DuckDB file**, and that difference decides where your
                history should live. Three commands tell you which of the two you have.
---

- **Who is affected** — you, if your history is held in Parquet: on object
  storage, in an Iceberg table, or in Sumimi's cold tier (the layer the history
  lives in). A sort key is worth about 8% there.
- **Who is not affected** — you, if all of it sits in DuckDB's own file.
  Reordering buys about 1.6% there, and there is nothing to chase.
- **Where it stands** — every number below was measured on one production
  dataset of 2,767,665 rows, and the last section hands you three commands that
  name your case.

So start with the format, not with the key. The [last section](#what-you-can-check-yourself) is three commands and a
directory listing — it is the part that tells you which of the two you have.

## What a sort key actually is

A sort key is the column order you write your rows in. It decides which rows
sit next to each other in the file, and that decides how well the file
compresses: a column that repeats the same few hundred values, in runs, is
cheap; the same values scattered at random are not.

The usual advice — *sort your table before you write it* — is a Parquet
lesson. It is worth measuring before you take it, because how much it is worth
depends on which format is holding your history, and the two popular answers
differ by five times.

Two words you will meet more than once. The **cold tier** is history kept as
Parquet shards — one directory per site per day — beside the DuckDB file that
holds the recent days; the **hot tier** is that DuckDB file. And a **visit
in one piece** means this: all the rows of one visit sit next to each other
in the file, with no other visit's rows between them. That is a property you
can see for yourself — sort the file by row position and check whether the
visit ids arrive in one unbroken run.

Everything below was measured on one dataset: **three sites, 45 days,
1,000,000 visits, 2,767,665 event rows, 56 columns**, written by a production
write path, on one machine running DuckDB 2.0.1 (macOS / arm64).

**One unit, said out loud, because every per-view number in this post is
one.** That dataset is **999,890 visits and 2,439,233 page views** — one
visit is **2.44 page views** on average. Every cost below is **per page
view**, not per visit. Multiply your own traffic accordingly: if you are
counting visits, multiply by 2.44 first. Every cost in this post is per page
view, not per visit — if you count visits, multiply by 2.44 first.


## The number to start with: 8.5% of a Parquet shard

The baseline is a Parquet shard written `ORDER BY created_at` — the arrival order, which is what
you get for free from a write path that appends. The change is to write it `ORDER BY (day, visit_id, event_id)`
instead. The rows, the schema and the file format are identical; only the
order of the rows inside the file changes.

Here is what that one change did to the same rows, and to the instances
holding them:

| what | arrival order | the visit key |
| --- | --- | --- |
| **the Parquet shard** | 19.1 bytes/row | **17.5 bytes/row** (−8.5%) |
| **a visit's rows sit together** | 24.0% of the time | **99.9%** |
| **the whole instance** | 55.7 MB | **50.6 MB** |

In words: the shard got **8.5% smaller**, and a visit's rows went from being
scattered 76% of the time to being together **99.9%** of the time. Nothing
about the data changed. Only its order.

**Read the two rows separately — they come from two different rounds.** The
first two rows are the **key experiment round**: the same writer, the same
format, one change to the row order, on the key dataset. The third row — the
whole instance — is the **four-way comparison round**, which re-measured the
same instance later on the product's current schema, with the archive job's
own Parquet shards in the picture. **The two rounds share the dataset but not
the schema, so the instance row cannot be subtracted from the shard rows.**
In particular, **55.7 MB to 50.6 MB is −9.2%**, and it is *not* the same
thing as the shard's 8.5%: the shard number is the key change alone, while the
instance number also carries the schema change between the rounds.

The instance row is the one to notice: **55.7 MB against 50.6 MB** — the
storage question closes there. ClickHouse is not in this table because it is
not comparable with it: ClickHouse's own file in the round that measured the
key change was **80.0 MB**, and that round has its own place below.

#
The shard got 8.5% smaller, and a visit's rows went from being scattered 76%
of the time to being together 99.9% of the time — the same rows, the same
schema, the same format.


### Why that key

Three columns, in this order, and each one earns its place:

- **`day`** first — a compromise, but a fixed 86,400 seconds, so partitions and
  filters like it;
- **`visit_id`** — it groups the rows of one visit together, which is the whole
  point;
- **`event_id`** — inside the visit, it orders the events.

Put the entity you will filter by first, then the entity you will aggregate
by, then a tiebreaker. For web analytics that entity is usually the session or
the visit.

**Same rows, same schema, same format — only the order of the rows
changed.**

## How much the key is worth on each side — and which round each number comes from

The key order is worth **about a tenth** of the file it applies to — and the
tenth is roughly the same on both sides of the comparison:

- **8.5% on the Parquet shard** — 19.1 → 17.5 bytes/row;
- **1.58× on the ClickHouse side** — its own file at 80.0 MB against our
  Parquet cold tier's 50.6 MB, on the same rows.**Those two numbers come from
  different rounds. Every number below says which
round it came from.** The 80.0 MB and the 50.6 MB are from the **round that
measured the key change**: the column store measured with the product's [current column layout](#where-the-difference-sits-column-by-column)
and the archive job's own Parquet shards. The 55.7 MB and the 50.6 MB in the
first table are the **key-change round** — the same instance measured again
in a later round, on the current product schema, with the archive job's own
Parquet shards. The later round's numbers are the smaller ones, because the
schema changed between the two rounds. Anywhere a number appears below, the
round it came from is named.

That number is what the trick is worth, and applying it to the Parquet side is
what closed the storage gap: **50.8 MB against 65.7 MB** for ClickHouse, and
against 92.3 MB for the same engine driven by another product. Not by
switching engines — by giving the rows the same key.

Before the key changed, ClickHouse was holding **65.7 MB** against **121.4
MB** for DuckDB's own file on the same rows — ClickHouse won on storage,
which is the opposite of what the two formats usually do. The key order was
the whole reason: it was already the good shape there, and ours was the
arrival order. *(This is the four-way comparison round.)*

Two more figures from other runs, kept separate because they are not the same
round. A re-run of the storage figure in the **four-way comparison round**
gave **50.8 MB**. And in one run of the comparison tool with the product's
*current* schema shape, the column store measured **80.0 MB** against the
Parquet cold tier's **50.6 MB** — 1.58× smaller — with the other product's
ClickHouse at 92.3 MB. *(That is the current-schema round; it is a third
round, and it is the one that has both numbers side by side.)*

**One key, two sides: 8.5% on a Parquet shard, and 1.58× against ClickHouse's
own file on the same rows.**

## The control: only the key changes

Before trusting any of this, hold everything else fixed. The table below takes
the same rows and writes them with several different keys, using the same
writer and the same format in every case. The column to read is bytes per row.

| bytes/row | the key |
| --- | --- |
| 19.1 | `created_at` (arrival order) |
| **17.5** | **`(day, visit_id, event_id)`** |
| **17.5** | **ClickHouse's key, our writer** |
| 28.9 | ClickHouse's own file |

**Two different keys land on the same 17.5.** The gain is not the format,
and not the engine — it is the key, and only the key. A key is the cheapest
thing in a database to change: one clause, no migration, no rewrite of the
query layer.

Read the last row as the counter-example: ClickHouse's own file is **28.9
bytes/row** on the same rows — its own storage, with its own key already in
place, is **65% bigger** than the same rows written by our writer under
ClickHouse's own key.

**Two different keys land on the same 17.5 bytes per row, so the key is what
you changed.**

## The exception: the same key is worth 1.6% in DuckDB's own files

**Here is the part that decides where your history should live.** The same
ordering, applied to DuckDB's own storage instead of to Parquet, is worth 1.6%
— not 8.5%.

| file | bytes/row | a visit's rows sit together |
| --- | --- | --- |
| DuckDB's own file, one bulk write, arrival order | 30.5 | 24.0% |
| DuckDB's own file, one bulk write, **the visit key** | **30.0** | **99.9%** |
| DuckDB's own file, the production write path | 43.4 | 24.0% |

The ordering did exactly what it was asked to do — the visits went from 24.0%
contiguous to 99.9% — and the file got **1.6% smaller**.

**Why the gap?** DuckDB compresses each column per row group, using a mix of
dictionaries, bit-packing and run-length encodings. **Dictionaries and
bit-packing do not reward adjacency** — the same set of values costs the same
whether they sit next to each other or are scattered across the file. Only the
run-length-ish encodings benefit from ordering, and they cover a minority of
the columns. Parquet's encodings, by contrast, are much more order-sensitive,
which is why the same key buys five times as much there.

So the rule that falls out of this is not "sort your table" in general. It is:
**sorting is a Parquet-sized lever**. In our numbers, moving the same
history from DuckDB's native file into Parquet took it from 30.5 to 17.5
bytes/row — far more than any reordering of the rows could have done.

The three encodings that make that true, in one line each: a **dictionary**
replaces each value with an index into a list of the distinct values, so it is
cheap exactly when the same values repeat; **bit-packing** stores a whole
number in the fewest bits its range needs; **run-length** encoding stores
"this value, this many times", so it is cheap exactly when the same value sits
next to itself. Only the third one cares about what is adjacent — which is why
the ordering bought almost nothing in DuckDB's file and 8.5% in Parquet.

**There is one thing in that explanation we have not worked out.** The claim
above is that only the run-length encoding rewards adjacency — but we did not
measure how many bytes each of the three encodings occupies, so we cannot say
what share of the 8.5% came from run-lengths and what share came from the
other encodings reading their column segment differently. **The mechanism is
an explanation, not a measurement**; the measurement is the 8.5%. The gap is
concentrated in the session id, the two long text columns and the five web
vitals — and the two most expensive columns here are the timestamp and the
session id.


## Where the difference sits, column by column

The same run, broken down per column, in bytes per row. The last column is the
difference; a negative number means the left side is smaller.

| column | our Parquet shard (B/row) | ClickHouse's file (B/row) | the difference (B/row) |
| --- | --- | --- | --- |
| `session_id` | 2.87 | 5.28 | **−2.41** |
| `page_title` | 0.30 | 1.93 | −1.64 |
| `url_path` | 0.30 | 1.52 | −1.23 |
| `lcp` · `inp` · `cls` · `fcp` · `ttfb` | 0.00 each | 1.00 each | −1.00 each |
| `created_at` | 3.57 | 2.28 | **+1.29** |
| `event_id` | 2.39 | 1.62 | **+0.76** |
| **all the columns** | **17.40** | **28.31** | **−10.91** |

The difference concentrates in three places: the session id, the two long text
columns, and the five web vitals. Two more things in the table are worth
reading. **A null map can cost a byte a row** — the five vitals are empty in
this traffic and ClickHouse charges for them anyway, while DuckDB's validity
mask is nearly free. And **the two most expensive columns here are the
timestamp and the session id**; both have known cheaper shapes, which is a
separate question from the key.

The last row is the sum of the columns, **17.40 against 28.31**. The whole
ClickHouse file is **28.9 bytes/row** — the difference between the two is
the file's own overhead, not more data.

**Those are two different units, and they do not add up to the same thing.**
28.31 B/row is the **sum of the compressed column bytes**; 28.9 B/row is the
**whole file**, which also carries the file header, the row-group indexes
and the block granularity. So 28.31 × 2,767,665 rows is about 78.4 MB of
column data, and the file that holds it measures **80.0 MB** — the extra 1.6
MB is the file's own overhead, not more data.

**The gap concentrates in the session id, the two long text columns and the
five web vitals — and the two most expensive columns are the timestamp and the
session id.**

## The other thing that makes a file bigger than its rows

A **dead block** is a piece of the file that was written once and is no
longer used — the data in it was deleted or rewritten, but the space was not
returned to the filesystem. A DuckDB file that has been appended to
accumulates them: the blocks are released by the engine but never handed back.
`pragma_database_size()` shows it:

```text
total_blocks  used_blocks  free_blocks  block_size
453           339          114          262144
```

**total_blocks is the number of blocks the file is divided into; free_blocks
is the part that is no longer used but has not been given back to the
filesystem.** So a quarter of the blocks are free. The same rows, written
once into a fresh file, take 322 blocks with none free.

**Two different "how much did we save" numbers live here, and they are
counted in different currencies.** **322 against 453 blocks** is a count of
blocks: the fresh file needs 29% fewer blocks, because the dead blocks are
gone. **43.4 against 30.5 bytes/row** is a count of bytes: the fresh file is
**30% smaller per row**. Neither number is derived from the other — the
blocks are a 256 KB unit, the bytes-per-row is a unit of data — and neither
includes the file's own overhead. So read them as "29% fewer blocks" and "30%
fewer bytes", not as two versions of one number.

**Which file you measure matters.** The dead blocks live on the **per-site
files** — the ones the write path appends to. The main file (`sumimi/data.duckdb`) holds only
the site list and the bookkeeping, and it is barely written at all. Run the
command below on one of the `sumimi/data.duckdb.sites/s_*.duckdb` files, not on the main one.

`VACUUM` does not shrink the file. A rewrite does, and on these files a rewrite was
worth **26%** — 118.4 MB down to 88.0 MB.

**The batch size is not the lever.** The same rows, written with different
append sizes:

| rows per append | bytes/row | the blocks that are free |
| --- | --- | --- |
| 5,000 | 43.2 | 25% |
| 20,000 | 43.0 | 27% |
| 100,000 | 41.0 | 26% |
| **one bulk write** | **30.3** | **0%** |

Twenty times the batch size, and the dead space does not move. Only the
rewrite clears it.

**A rewrite gave 26% back — 118.4 MB down to 88.0 MB — and neither a bigger
append batch nor `VACUUM` gave back anything.**

## What this means for a two-tier design

The measurements above are about a sort key, but the shape they suggest is a
design you can copy: keep the last few days in the format that writes fastest,
and move the rest into the format that stores best.

In one full round on the dataset above (1,000,000 visits · 2,767,665 rows, one
machine), the four ways of holding the same rows came out like this. **100
small batches** means the rows written a hundred times over in small chunks —
the way real traffic arrives, rather than one bulk write. The per-page-view
column is per page view, not per visit: our dataset is 999,890 visits and
2,439,233 page views.

| how the rows are held | on the disk | per page view | 100 small batches | summary query | top pages |
| --- | --- | --- | --- | --- | --- |
| **ClickHouse** | 65.7 MB | 27 B | 1,025.2 s | **20 ms** | 19 ms |
| **DuckDB's own file** | 121.4 MB | 50 B | **98.2 s** | 87 ms | **10 ms** |
| **DuckDB plus a Parquet cold tier** | **50.8 MB** | **21 B** | 88.1 s | 114 ms | 25 ms |

Two things to read out of it. **Column stores read fast and write slowly;
DuckDB is the other way round** — and small batches are what decides what a
product feels like, so that column is the one to watch. **The hot tier and
the cold tier are not the same product**: the hot tier is DuckDB's own file,
the fastest to write and the fastest to answer a top-pages query, and also the
biggest thing on the disk. Turning the cold tier on **took the instance from
121.4 MB to 50.8 MB (−58%)** while the top-pages query went from 10 ms to 25
ms.

**Read the right-hand column as what you would have after the change.** Each
row is a configuration; the DuckDB + Parquet cold tier row is the one you get
after sealing the old days into Parquet, not the one you start with.

That is the trade in one line: **storage down by more than half, and the
queries pay for it — but not all of them by the same amount.** The summary
query went from 87 ms to 114 ms, which is **1.3× slower**. The top-pages
query went from 10 ms to 25 ms, which is **2.5× slower** — that is where the
2.5× comes from, and it is the one that matters for a panel. The storage side
is settled. The query side is where the work went, and for a column store the
way to buy it back is an index.

**Storage down by more than half (121.4 MB → 50.8 MB, −58%); the top-pages
query 2.5× slower (10 ms → 25 ms).**

## What to do with this

1. **Find out what is holding your history** — one directory listing answers
  it, and the [next section](#what-you-can-check-yourself) has the command.
2. **If it is Parquet — on object storage, in an Iceberg table, as a cold tier —
  the sort key is worth about 8%.** Put one entity's rows next to each other
  and measure it; the measurement is cheap.
3. **If it is DuckDB's own file, do not expect much.** Reordering buys about
  1.6% there. Moving the same history to Parquet buys far more — 30.5 against
  17.5 bytes/row in our numbers.
4. **Measure the file, not the row count.** `pragma_database_size()` shows the dead blocks; a row
  count does not. The hot file was 30% bigger than its contents and no amount of
  counting rows would have said so. Run it on a per-site file — that is where
  the dead blocks are.
5. **Budget for a rewrite.** Rewriting a DuckDB file into a new one gave back
  26% — 118.4 MB down to 88.0 MB. Nothing else we tried did — not a bigger
  append batch, not `VACUUM`.
6. **Coming from Umami or Plausible?** The key is not something you can add to
  rows that are already in the old shape — you have to bring the rows over in
  the new shape. The `sumimi migrate` command does that inside your own instance, with no
  download; the [after the migration](/blog/after-the-migration/) article walks through what it produces.

**Find out what is holding your history before you change anything — the same
sort key is worth 8% in one format and 1.6% in the other.**

## What you can check yourself

Three things: **which format is holding your history**, **how much of your
disk is dead space**, and **what that means for the disk you are buying**.

**The commands below all assume Sumimi is installed** — `sumimi --help` lists the full
set, and every command in this post is one of them.

#
One dataset, one machine, two rounds each named where it appears — the raw
output is in the public repository, and every number in this post can be
checked.


### 1 · Which format is holding your history

Your instance is one directory. Beside the main `.duckdb` file there are two
directories, and they tell you the answer without any of this post's theory:

```bash
ls -la /var/lib/sumimi/sumimi/
# data.duckdb          ← the hot tier: the recent days
# data.duckdb.sites/   ← one file per site, still the hot tier
# data.duckdb.cold/    ← the cold tier: Parquet shards
```

Those names are the defaults: the instance directory is `sumimi/` (set by `SUMIMI_DIR` or
`--dir`) and the data file inside it is `data.duckdb`. If you named your file something
else, the two directories are named after it — `<your file>.sites/` and `<your file>.cold/`.

**If `data.duckdb.cold/` exists and has shards in it, your history is in Parquet** — and the
sort key is worth about 8% there. **If that directory is missing or empty,
skip the rest of this section**: there is no Parquet to reorder, and the only
thing left to do is the dead-space check in part 2.

The path inside it is deeper than one directory per day: it is **one
directory per site per day**, under a schema version level:

```text
data.duckdb.cold/v20/<site>/part=<date>/<table>.sumimi.<start>.<end>.parquet
```

`v20` is the schema version, and it is a level of the path on purpose: the
shards of one version share one schema. So the command that finds them is:

```bash
find /var/lib/sumimi/sumimi/data.duckdb.cold/ -name '*.parquet' | head
```

**If that directory is missing or empty, all of your history is in DuckDB's
own file**, and reordering buys about 1.6% — there is nothing to chase there.
You can check whether the cold tier is switched on with `sumimi config`: it prints the
whole configuration as a Rust debug dump — dozens of lines — and the one to
read is `cold_interval_secs`, the sealing clock. It is `0` when the cold tier is off; the
default is `3600`, so the tier runs.

#
Run the directory listing and the compression first, before changing anything:
the format decides whether this key is worth 8% or 1.6%, and one file decides
how much of your disk is dead space.


### 2 · How much of your disk is dead space

The single command that answers it — `sumimi compact` — measures the file, compares it with
the data inside it, and tells you whether there is anything to gain. It
rewrites the file only when there is:

```bash
sumimi compact --db /var/lib/sumimi/sumimi/data.duckdb
# data.duckdb: 86.4 MB on the disk, 86.1 MB of data — nothing to gain
# data.duckdb: 118.4 MB → 88.0 MB (30.4 MB given back)
```

The first line is the check: **"nothing to gain"** means your file is tight
and there is no dead space to reclaim. The second is the rewrite — the one
thing that gives dead blocks back.

**When do you get which line?** The rewrite is worth its cost only when
there is something to take, so `sumimi compact` prints *nothing to gain* when the dead
space is **under 1 MB and under 5% of the file** — a tight file is left
alone. The second line above is a file with 30% dead space: that one is
rewritten. If you want the rewrite anyway, `--force` does it.

The same numbers are visible without rewriting anything, through DuckDB itself
— and remember that the dead blocks are on the **per-site files**, so run it
on one of those:

```bash
duckdb /var/lib/sumimi/sumimi/data.duckdb.sites/s_<site>_<hash>.duckdb
# D SELECT total_blocks, used_blocks, free_blocks, block_size
#   FROM pragma_database_size();
```

**free_blocks is the dead space**, and it is the number no row count would
ever show you.

#

### 3 · What that means for the disk you are buying

Multiply your daily page views by the per-page-view cost and you have the disk
you will need. The figures below are the measured ones from this post — 21
bytes with the cold tier on, 50 bytes with DuckDB's own file alone, and 1 396
bytes on Umami + PostgreSQL — what the disk actually took on our dataset:

**Where do I find my own page-view count?** The panel's overview page shows
it for the period you are looking at, and `sumimi summary <site-id> --from 365d` prints the same number for the
last 365 days from the command line.

**The unit is the page view, not the visit.** Our dataset was 999,890 visits
and 2,439,233 page views — 2.44 page views to a visit — so these per-page-view
figures are what you multiply your own page views by.

| your traffic | Umami + PostgreSQL | Sumimi, DuckDB only | Sumimi, cold tier on |
| --- | --- | --- | --- |
| 100 page views a day | 51 MB a year | 1.8 MB a year | 0.77 MB a year |
| 10 000 page views a day | 5.1 GB a year | 183 MB a year | 77 MB a year |

A 40 GB disk with 10 000 page views a day holds about **eight years** of
Umami + PostgreSQL. On Sumimi it is **decades** — the disk stops being the
thing that ends your subscription. That is the disk argument, in one table.

**Two commands tell you which format holds your history, one tells you how
much of your disk is dead space, and the table above turns both into the disk
you need to buy.**

## What these numbers do and do not cover

- **One dataset, one machine**: 2,767,665 rows · 56 columns · three sites ·
  DuckDB 2.0.1 (macOS / arm64).
- **Two rounds, and they are named where they appear**: the key-change round
  (55.7 MB → 50.6 MB, ClickHouse 80.0 MB at 28.9 B/row) and the four-way
  comparison (55.7 MB, 65.7 MB, 121.4 MB, 50.8 MB). The two share the dataset
  but not the schema, so they are not comparable line by line.
- The Parquet side was written with ZSTD at its default level (level 9 gives
  47.6 MB, 0.9 MB smaller); the DuckDB side uses the engine's own per-column
  choices.
- **Which internal step frees the blocks, we did not establish** — the
  appender's row-group handling, or the WAL checkpoint. What we do know: **a
  rewrite gives them back and a bigger batch does not**.
- The method is written up in [version by version](/blog/version-by-version/); the raw output is in the [`benchmarks/duckdb-vs-clickhouse-sort-key-2026-12-05`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks/duckdb-vs-clickhouse-sort-key-2026-12-05) folder of the
  public repository.

**One dataset, one machine, two named rounds — and the raw output is in the
public repository, so every number in this post can be checked.**

## Start now: three commands

Run these before you change anything. The first two name your case, the third
tells you how much of your disk is dead space.

```bash
ls -la /var/lib/sumimi/sumimi/
find /var/lib/sumimi/sumimi/data.duckdb.cold/ -name '*.parquet' | head
```

If the second command prints a Parquet file, your history is in Parquet and a
sort key is worth about 8% there. If it prints nothing, your history is in
DuckDB's own file and reordering buys about 1.6% — there is nothing to chase
there.

```bash
sumimi compact --db /var/lib/sumimi/sumimi/data.duckdb
```

That one measures the file against the data inside it, and rewrites it only
when there is something to take. The key, the cold tier and the batch size are
all in [the section above](#what-you-can-check-yourself).

**Run the listing and the compaction before you change anything: the format
decides whether the key is worth 8% or 1.6%, and one file decides how much of
your disk is dead space.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
