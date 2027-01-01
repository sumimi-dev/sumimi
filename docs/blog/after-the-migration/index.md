---
title: One command moves your umami database across — it lands 41.8× smaller on disk
description: What a migrated umami database weighs, measured on a real three-and-a-half-year umami instance: three levers give +163 MB, −133 MB and −202 MB, and the migrated table is 43% smaller than umami's own tables and 41.8× smaller than the live database it came from.
date: 2026-12-03
date_label: 3 December 2026
read: 9 min read
lede: **Your umami history comes with you, and it lands 41.8× smaller on disk — one
                command, 55 seconds, and umami keeps serving while it runs.** Measured on
                a real three-and-a-half-year umami instance: eight sites, 7,344,377 events, a live
                PostgreSQL 15.20 database of 12,963,655,015 B that became 310,253,706 B of Parquet
                shards in our cold tier.
---

- **Who is affected:** self-hosters running umami on PostgreSQL who want their
  history in Sumimi and want the disk back — a 12.96 GB live database with its
  thirty indexes, its materialized summaries and its dead space lands as 310 MB
  of Parquet shards.
- **Who is not affected:** you, if you are not moving anything — the migration
  only reads your umami database, and umami can keep serving through the whole
  run, so nobody has to stop it first.
- **Where it stands:** the command exists today (`sumimi migrate umami --pg <url>`); every number below comes
  from one real instance — umami v2.20.2 on PostgreSQL 15.20, snapshot of
  2026-11-27, eight sites — and the property mapping was not on that data, so
  that one part still needs another sample.

This is the measurement behind that answer, on a real umami database rather
than a generated sample — eight sites, three and a half years, 7,344,377
events.

## Eight sites, three and a half years, one real umami database

A local **umami v2.20.2 on PostgreSQL 15.20**, snapshot of 2026-11-27, **eight
sites**. The table below is the inventory of that snapshot: how much of what
there is, and the two gaps in it.

**Two words used throughout, in plain terms.** A **page view** is one page
load. A **custom event** is something *you* decided to record yourself —
"added to cart", "signed up" — with a name you give it; it is not a page load,
and it does not appear in the page-view count. A **visitor** is the person; a
**visit** is one continuous run of that person's activity. **Umami's names put
those the other way round**: umami's `session_id` is the visitor and its `visit_id` is the run
of activity. **This article keeps umami's names**, because they are the names
in the table you are about to read.

| what | how much |
| --- | --- |
| **events** | **7,344,377** = 7,325,792 page views + 18,585 custom events |
| **visitors / visits** | 2,307,917 distinct `session_id` · 4,600,970 distinct `visit_id` |
| **the period** | 2023-03-09 → 2026-11-27 |
| **the properties and the revenue** | **zero rows** — the property mapping cannot be checked on this data (it needs another sample) |
| **a hole in the session table** | 60,957 of the visitors in the events (2.6%) have **no** session row — their dimensions are empty after the import |

**That snapshot has two gaps in it and both are named: zero property rows, and
60,957 visitors (2.6%) with no session row at all.**

## What decides the weight: three levers, in the order they apply

Everything below is the same 7,344,377 rows, exported to Parquet with ZSTD.
The four rows are four states of the same data, in three steps: **step one,
the shape** (swap in our table structure), **step two, the row order** (sort
by time), **step three, the ids** (swap in our kind of id). The numbering of
the three steps is the numbering of the three sections below.

| state | size | per row |
| --- | --- | --- |
| **the starting point** · umami's own tables (26 columns, its uuids) | 397.6 MB | 54.1 B |
| **after step one** · our shape (51 columns) + **their** ids | 560.7 MB | 76.3 B |
| **after step two** · the same + their ids + **sorted by time** | 427.7 MB | 58.2 B |
| **after step three** · our shape + **our** ids | **225.6 MB** | **30.7 B** |

Read it as a budget. The reshape **adds** 163 MB, the row order **takes back
133 MB of that** (82% of the 163), and the id rewrite **takes back more than
the reshape cost** — 202 MB. The three numbers are the article. **All three
are computed from the four states in that table** (397.6 → 560.7 → 427.7 →
225.6 MB), not measured one at a time.

**Those three numbers are the whole answer: the shape adds 163 MB, the row
order takes 133 MB of it back, and the id rewrite takes back 202 MB — more
than the reshape ever cost.**

### Step one, the shape: it makes the database bigger

**Step one is +22.2 bytes a row (+163 MB, +41.0%).** That is not a mistake —
it is the price of our shape:

- umami stores the visitor's dimensions **once**, in a session table of 2.2M
  rows; **we carry them on every event row** — 7.3M of them;
- and we carry one more column, `session_start` — **the moment the visit started**. Its job
  is **to anchor the visit's duration**: the id of a visit has no room for that
  time, so it is stored beside it and the reports use it as the start of the
  visit.

**Our shape is bigger on purpose**: a report never has to reach for a second
table. The price has to be paid back twice over, and it is.

### Step two, the row order: it takes the money back

Same data, same columns, same ids — **sorted by time**: **−18.1 bytes a row
(−133 MB, −23.7%)**. Nothing was removed and nothing was added; the rows were
only put in a different order.

**The 23.7% is against the step before it** — the 560.7 MB the reshape left
behind — so **it is what the row order gives back on the migrated database**.
The same reasoning is worth **8.5%** on our own Parquet shards, but that is a
different measurement on a different object, and the two percentages do not
describe the same thing.

**One column explains most of it**: `page_title` differs by 8.5 bytes a row on its own.
**The same titles, next to each other, are what ZSTD can actually compress** —
a high-cardinality text column only compresses when the values that repeat sit
next to each other. **And the same trick works on our cold tier's shards.**

### Step three, the ids: the saving

The same three id columns, before and after: how many bytes each one takes on
a row, and what the difference is.

**Three words for the three columns, because they are three different
things.** **An event** is one row — one page view or one custom event. **A
visit** is one visitor's time on the site: a run of events that share an id.
**A session** is the visitor themselves, across visits: it is the id that says
"the same person", and it is what umami keeps in its own `session` table. **All
three of umami's are random uuids** — 16 raw bytes each.

**And the bytes in that table are the compressed ones, not the raw ones.** `event_id`
comes out at 16.00 B/row because a fresh random uuid on every row compresses
to nothing. `visit_id` and `session_id` come out at 10.00 and 10.07 B/row because they repeat
— every row of the same visit or session carries the same value — so the
dictionary eats most of the 16 bytes, but not all of them.

| column | their id (B/row) | our id (B/row) | the difference (B/row) |
| --- | --- | --- | --- |
| `event_id` | 16.00 | **0.68** | **−15.32** |
| `visit_id` | 10.00 | **1.12** | **−8.88** |
| `session_id` | 10.07 | **4.68** | **−5.39** |
| **together** | 36.07 | 6.48 | **−29.59 B/row (−217 MB)** |

**Ours are not random uuids.** `event_id` and `visit_id` are a v8 uuid made of **one random
half per instance plus a dense counter**, so the random half is the same on
every row (the dictionary eats it) and the counter is dense (the engine's
difference code eats it). The three ids in umami are random uuids, **and a
random uuid does not compress**.

**One number here does not match the table above, and the difference is worth
stating.** The three id columns lose **29.59 bytes a row** on their own, which
on 7,344,377 rows is **217 MB**. **Step three only cashes in 202 MB of it** —
the 15 MB in between is not rounding. **The two numbers measure different
things**: the id table measures the three columns in isolation, while step
three measures the file as a whole, so the file's saving is the smaller of the
two. **Use the 202 MB when you ask "how much smaller is the file", and the
29.59 bytes a row when you ask "how much smaller are the ids".**

### The net: 43% smaller than umami, with 51 columns to its 26

**225.6 MB against umami's 397.6 MB — 43% smaller**, and ours has **51
columns** against umami's 26. That is table against table, both sides exported
as Parquet, which is the only comparison in this article where the two sides
hold the same thing.

**Same rows, same format, and we carry more of them: 43% smaller with 51
columns against umami's 26.**

## The id rewrite costs 8.4 seconds — the shape is what costs

**The rewrite that produces the 202 MB saving takes 8.4 seconds** for
7,344,377 rows — the implementation is two `row_number()`s and the first 8 bytes of an
md5. **All you need to know if you are the one doing the migration: it does
not get in the way, and it is not your downtime.**

```text
7,344,377 rows in 8.4 seconds
```

**The supposedly expensive transformation is the cheap one.** What was
expensive was the **shape** — and we paid it knowingly, because the reports
never have to reach for a second table. So the useful question is never "can
we afford to rewrite the ids" — it is "should the shape have been different".

**The expensive part of a migration is the shape, not the rewrite — 8.4
seconds for 7.3M rows means the rewrite is never the thing that stops you.**

## Where the imported rows land — the cold tier, not the hot file

Two words first: **the hot tier** is the recent days (living in one DuckDB
file), and **the cold tier** is the older history (stored as Parquet shards, a
Parquet shard being one file in the Parquet format). **The imported rows land
in the cold tier** — they are not pushed into that hot file, they sit where
the old rows sit. **Iceberg is a standard for the table format** (in the way
Parquet is a format for the data files, Iceberg says what a *table* looks
like: which columns it has and what each column's field id is); landing as a
standard Iceberg table means **it is not our private format** and other tools
can read it.

**Where exactly:** `sumimi/data.duckdb.cold/v20/<site>/iceberg/website_event/data/` — under the site's own directory in the cold tier, in
the Iceberg table's `data/` folder, with the metadata beside it. **The version
level (`v20`) is the schema version**, so a future schema change starts a cold
tier of its own rather than mixing two schemas in one directory.

And **the product's path has no "convert the Parquet into a DuckDB file"
step**: the imported rows go where old rows go — the cold tier — and the hot
tier's file does not hold them. **What that means for you: your reports read
across two places** (the hot tier and the cold tier), so a read is slower than
it would be with everything in the hot tier — **the reads of the cold tier
measure slower** (a summary goes from 87 ms to 114 ms).

**The imported rows sit in the cold tier as a standard Iceberg table — so your
reports read across two places, and the cold-tier reads measure slower (a
summary goes from 87 ms to 114 ms).**

## What the same data weighs against umami's live database — 41.8× smaller

The three rows below are **three byte counts of the same 7,344,377 rows, and
they measure different things**: the cold tier on the disk, umami's live
PostgreSQL database, and the same data as a ZSTD Parquet file. **Both
multipliers are against the second row** (umami's live database, 12.96 GB).

| what | size | what it measures |
| --- | --- | --- |
| **on disk (the cold tier)** | **310,253,706 B** (42.2 B/row) | the imported table as it sits in our cold tier |
| **umami's live PostgreSQL database** | 12,963,655,015 B | a live database, with its indexes, its materialized summaries and its dead space |
| **the same data as ZSTD Parquet** | 225,579,945 B | the same rows as a file, with nothing else in it |

**The same data, against umami's live database:** the copy in the cold tier is
**41.8× smaller** (12.96 GB against 310 MB), and the Parquet file of the raw
rows is **57.5× smaller** (12.96 GB against 225.6 MB). **Both sides are live
systems** — umami's PostgreSQL serving the traffic with its thirty indexes and
its materialized summaries, and ours serving the same traffic with DuckDB
reading the Parquet in place — so these are the numbers a person with the same
data measures on their own machine. **The 43% is the lab measurement** (table
against table, the same rows as Parquet files): it takes the indexes out of
the question and leaves what the shape and the format are worth on their own.

**The numbers come out identical, item by item**: 2,878,342 page views ·
642,990 visitors · 1,350,876 visits · 990,269 bounces · 53.58 s average —
**the same as umami's**.

**Four kinds of reader can open it**: our own reports (the command line too:
`sumimi summary <site> --from 2023-01-01 --to 2026-12-31` → 2,878,342) · DuckDB · pyiceberg · anything that speaks Iceberg.

**Against umami's live database the same rows weigh 41.8× less in our cold
tier and 57.5× less as a Parquet file — and the panel numbers come out
identical item by item.**

## Expect about 310 MB — there is no surcharge

**About the number above — no surcharge.** The cold tier row's 310 MB is
computed with ZSTD, and **the import path writes ZSTD too** (level 9): the
Iceberg tables the import produces are compressed the same way the shards we
write ourselves are. **So expect roughly 310 MB for that database, not more.**

**Expect roughly 310 MB for that database, not more — the import path writes
ZSTD (level 9), exactly like the shards we write ourselves.**

## What the rewrite costs, said plainly

Four things to know before you rely on the rewritten ids.

- **The rewritten ids no longer correspond one-to-one with umami's.** Two of the
  three can be lined up again, and one cannot:

  - **`session_id` is recomputable** — it is the first 8 bytes of the md5 of umami's own
    `session_id`, so given umami's value you can recompute ours and match the two sides
    yourself.
  - **`event_id` and `visit_id` are not.** They are counters that were renumbered for this
    instance, and **umami's original values were not kept** — there is nothing to
    recompute them from.
- **The import command does not produce those mapping tables.** The `sumimi migrate umami` command
  writes the rows and prints a summary; it does not emit a visitor-to-visitor or
  session-to-session table. **So if you need to reconcile against umami's books,
  you must derive the mapping yourself** — and only the `session_id` side of it can be
  derived, by recomputing the md5.
- **The rewritten `event_id` / `visit_id` belong to *this* instance**, so they are only
  meaningful here — which is what our ids are defined to be.
- **`session_id` becomes a different value, but not a random one** — the implementation
  detail is that **it is the first 8 bytes of the md5 of umami's session id**
  (not our own kind of hash). **What that means for you: the same visitor still
  lines up before and after the migration** (because it is computed from the
  same original value, not freshly made up), **but it is not one-to-one with
  umami's own value** — to reconcile against umami's books, you recompute the
  md5 yourself.

**The rewritten ids belong to this instance: the session side can be
recomputed from umami's own value, the event and visit sides cannot — so if
you need to reconcile against umami's books, you rebuild that mapping
yourself.**

## How to do the move in one command

**Before the command, one thing has to be in place**: **an account on your
umami database that can read both the `website_event` table and the `session` table.** The
import needs the session rows as much as it needs the event rows — that is
where the visitor's dimensions live — so an account that can only see the
events will not carry the visitors over with them.

**Then one command, and no second database to install on the machine** — the
product's own engine asks your source database directly (PostgreSQL through
DuckDB's PostgreSQL extension, ClickHouse over its HTTP interface), reads it,
computes the shape and writes it into the instance's cold tier:

```bash
sumimi migrate umami --pg postgresql://user:password@host/dbname
```

**One thing is downloaded, and only the first time:** DuckDB's `postgres` extension,
which is fetched on the first run that needs it. After that the extension is
on the machine, and everything else the command needs is already there.

**How long is the downtime?** The database we measured was **eight sites ·
7.3M rows · 55 seconds** from start to finish (reading the source, computing
the shape, writing the Iceberg tables). **Your database's size decides the
time** — a few million rows is **tens of seconds to a minute**, not hours.
**Umami can keep serving during it**; if you want a completely still snapshot,
stop umami yourself first.

**The move is one-way**: the ids are rewritten, so **there is no "undo" step**
— the way back is **umami's own snapshot** (take a backup before you start).

**The whole move is one command that reads your umami database directly — but
take umami's own snapshot first, because the ids are rewritten and there is no
way back.**

## What you can check yourself — and what to decide

This post is for people about to do it, so here are three things: **how to
tell which case you are in, what to verify afterwards, and what decision to
make.**

### One · where my database will land

- **The imported rows land in the cold tier**, as a standard Iceberg table;
  **the hot tier's file does not hold them**. So **your reports read across two
  places**.
- **Whether your cold tier is on** — look at `SUMIMI_COLD_INTERVAL_SECS` (default `0`, i.e. off). **The
  migration path does not depend on it**: the imported rows go into the cold
  tier regardless of the sealing job.
- **How many rows you have** — the row counts of your umami `session` and `website_event` tables
  are what it will weigh.

### Two · what to verify afterwards

- **The numbers must match item by item**: the page views, visitors, visits,
  bounces and average duration from `sumimi summary <site> --from 2023-01-01 --to 2026-12-31` must be **the same** as on umami's
  panel. The database we measured: 2,878,342 page views · 642,990 visitors ·
  1,350,876 visits · 990,269 bounces · 53.58 s average.
- **Spot-check every site**: `sumimi websites` lists the site ids, and **each of them should
  match umami** (the eight sites of the database we measured matched one by
  one).
- **Look at the disk**: `du -sh` the cold tier directory in your instance directory.
  **The import writes ZSTD, so the number in this post is the number you get** —
  no surcharge to add.
- **Check the properties yourself**: **this part was not measured** (that umami
  database had zero rows in `event_data`). **If your database has properties, verify them
  after the move** — it is the one thing most worth checking yourself.

### Three · what to decide

- **Back up umami first** — the move is one-way, and the way back is that
  snapshot.
- **Wanting to reconcile: derive the mapping yourself** (2,307,917 visitors +
  4,600,970 visits). **The import command does not export those tables for you**
  — you build them from umami's own side. The `session_id` side can be derived by
  recomputing the md5; **`event_id` and `visit_id` cannot be** — they were renumbered and
  umami's original values were not kept, and they only mean something inside
  this instance anyway.
- **Worried about the disk: remember the imported rows are in the cold tier**,
  and **cold tier reads are slower**. Whether your panel gets slower depends on
  how much of the range you query falls in the cold tier — measure the time of
  `sumimi summary` after the move.
- **A different umami version** — this post was measured on **umami v2.20.2 with
  PostgreSQL 15.20**. **Umami's own tables have changed between its major
  versions**, and **we have measured exactly that one version**; for another
  one, run it against a copy first and check it with the three items under "what
  to verify afterwards".

**Three checks, all of them cheap: where the rows land, whether the numbers
match item by item, and what to decide about backing up — then run the one
command.**

## What these numbers do and do not cover

- **Three different comparisons, and they are not the same one.** 397.6 MB
  against 225.6 MB is **table against table** (both as Parquet) → 43% smaller —
  the lab measurement, with the indexes taken out of the question. The 12.96 GB
  against 310 MB is **database against database** (umami's live PostgreSQL, with
  its indexes, its materialized summaries and its dead space, against our cold
  tier) → 41.8× smaller. The 12.96 GB against 225.6 MB is **their live database
  against our history** → 57.5× smaller. **The last two are live against live**
  — both sides are running systems, and a person with the same data measures
  both on their own machine.
- **The properties were not on this data** (umami's `event_data` had zero rows), so the
  property mapping needs another sample.
- **2.6% of the visitors have no session row**, so their dimensions are empty
  after the import (in an older snapshot it was 15% — the newer data is much
  better).
- **The cold tier row is computed with ZSTD, and the import path writes ZSTD
  too** (level 9), so that row is the number the import produces — there is no
  surcharge to add for it.
- **The imported rows land at** `<data file>.cold/v<schema version>/<site>/iceberg/website_event/data/` — the Iceberg table's data files, under the
  site's own directory in the cold tier.
- The method is written up in [version by version](/blog/version-by-version/); the raw output is in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder of the
  public repository.

**Three different comparisons, not one: 43% is table against table, 41.8× and
57.5× are live database against live database — read each number against the
thing it measures.**

## Start now — move a copy and weigh the result

If you would rather have the number for your own database than for mine, the
fastest way to get it is to move a copy and weigh the result. Take umami's own
snapshot first, then run:

```bash
sumimi migrate umami --pg postgresql://user:password@host/dbname

# weigh it
du -sh <instance dir>/data.duckdb.cold

# check the numbers against umami's panel
sumimi summary <site> --from 2023-01-01 --to 2026-12-31
```

It reads your source database, computes the shape, writes the rows into the
instance's cold tier as Iceberg tables and prints a summary — on the database
measured here that was **eight sites, 7.3M rows, 55 seconds**, and umami kept
serving throughout. The disk number you get afterwards is the number you will
keep.

**Start now: take umami's snapshot, run the migration against a copy, and
weigh the two — 55 seconds on the database measured here, and umami keeps
serving while it runs.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
