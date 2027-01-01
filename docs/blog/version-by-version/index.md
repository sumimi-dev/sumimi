---
title: The event row went from 44.44 to 16.26 bytes (−63%) — every storage change we shipped, and what it cost
description: Every storage change we shipped from v0.5 to v0.8, measured before it was made: the engine, one file per site, the id layout (the event row 44.44 → 16.26 bytes, −63%), the properties (−97.3%), the vocabulary, and the sort key (a Parquet shard −8.5%). What each one saved on disk, what it cost, and how to measure your own disk today.
date: 2026-12-03
date_label: 3 December 2026
read: 11 min read
lede: **Between v0.5 and v0.8 every release changed one thing about the shape of the
                data (v0.8 changed more than one), and each change was measured before it was made:
                on the same traffic and the same disk the event row went from 44.44 bytes to 16.26
                bytes, −63%.**
                This is the running ledger of that: **v0.5 → v0.8**, five versions, the bytes
                each one took off the disk and the price each one charged — including the change that
                made things worse. **The version you are running today you can look up
                yourself**: every row carries it in the `ver` column (the same column
                this page keeps coming back to).
---

- **Who is affected:** everyone who self-hosts and runs out of disk, and most of
  all an instance carrying many sites (v0.5.4) or a report that filters by
  properties (v0.7). The shape of the data changed six times between v0.5 and
  v0.8, and every one of those changes was measured before it was made.
- **Who is not affected:** an instance with a single site that never filters by
  properties. v0.5.4 barely touches it — the cache only drops when one instance
  carries many sites — and the one loss in v0.7 (a property-filtered report goes
  from 0.6 ms to 6.5 ms) never happens. If your disk and your reads are both
  fine, nothing on this page is urgent.
- **Where it stands:** v0.5 through v0.8 are released and measured; **v0.9 is
  not released** (the latest release is v0.8.0), so the reads have a direction
  and a plan but no timetable and no measured speed-up. Each version's own
  before-and-after pair is comparable, and the absolute sizes across versions
  are not. **The one thing worth doing today is to measure your own disk** —
  three commands at the end of this page.

## Every number here compares inside one round — how to read it

Every number below comes from a before-and-after measured in one round, on one
fixture, on one machine. That means **each version's own pair is comparable**,
and **the absolute sizes across versions are not**. Reading 372 MB next to
16.26 bytes/row as one series would be a mistake, and we made it once
ourselves: one round measured the `full` tier and another the `default` one, and the
gap between them looked like a product change.

**What "tier" means here**: **a tier is which configuration and dataset a
measurement was taken with**. The `full` tier fills every column, the `default` tier is
the scoreboard's default setup, and the `aligned` tier gives several systems the
same set of fields. **The three use different datasets and configurations, so
their absolute sizes cannot be compared with each other** — only the
before-and-after pair inside one tier can.

There is a second reason each release can be checked on its own. Since v0.6
the event row carries the version string of the deployment that wrote it —
**`ver`**, exactly as the client reports it — so a number that moved can be read
next to the version that moved it.

So the question this page answers is a narrow one, and it is worth stating
plainly: **on the storage side, what did each change actually save, and what
did it cost?** Everything else about a release is in its own release notes.

**Read each version's before-and-after pair on its own, and never line the
absolute sizes up across versions.**

## v0.5 — the engine wins the disk and loses the memory

The first release decided which engine holds the facts: DuckDB against SQLite,
on the same three years of history (**6,227,088 page views and 1,026,291
events**), seeded into both on the same machine, with the same load. **DuckDB
wins the disk (8×) and the latency (95–238×), and loses the memory (6.6×).**
The trade is not "one engine is better": it is disk and latency against memory
— and the memory is the one a small VPS is short of. **Those four numbers and
the full comparison of the four backends** are covered in more detail in [the four storage backends](/blog/why-four-backends/)
(which also has SQLite, PostgreSQL and ClickHouse), so they are not repeated
here.

**Because the memory has to be held down too, everything after this changes
the shape of the data.**

## v0.5.4 — one file per site, and the cache drops from 211 to 39 MB

Until then one database file held every site's facts, so a query for one site
read the row groups of *every* site. The change was to give each site its own
file inside the same instance.

| what | one file, all the sites | one file per site |
| --- | --- | --- |
| summary | 27.7 ms | **14.4 ms** |
| breakdown | 4.8 ms | **0.6 ms** |
| how much the database caches | 211 MB | **39 MB** |

**The third row is a cache, not a speed.** The "buffer manager" is the part of
the database that manages its cache — it keeps data it has read in memory so
the next read of the same data does not go to the disk. **Here is where the
211 → 39 MB comes from**: with one file for all the sites, that cache ends up
holding **every site's rows** (asking about one site reads the others in too);
with one file per site, **each site's cache holds only that site's rows**, and
each site is a lot smaller — so the total falls to 39 MB. **If you only run
one site, this release barely affects you**: it saves memory for the people
who run many sites in one instance.

**And the speed comes from the table being per site, not from the instance
being per site**: one instance carrying every site is as fast as a dedicated
instance — so "one file per site" is not "one process per site", it is still
**one process**.

**One file per site is still one process: the win is a smaller cache, and it
only shows when one instance carries many sites.**

## v0.6 — the event row shrinks from 44.44 to 16.26 bytes

Two columns were the reason, and both were ids. The last column is the
mechanism: why the smaller number is the smaller number. **That column needs
two words**: **a dictionary** is the way to store a repeated value once and
keep the index of it for everything else; **a difference code** is the way to
store only the difference between two neighbouring rows.

| column | before | after | the mechanism |
| --- | --- | --- | --- |
| the visitor's id | 15.99 B/row | **3.41 B/row** | eight bytes instead of sixteen — and the same eight bytes, so the dictionary eats them |
| the visit's id | 15.99 B/row | **0.39 B/row** | a counter: the ids of an instance are a dense sequence, and the engine's difference code eats them |

**The event row: 44.44 bytes → 16.26.** **The same traffic on the same disk:
−63%.** On a small box that is the difference between a year of history and
three.

The same release brought the **archive** — the Parquet cold tier, which the
reports read in place, and whose shards carry the field ids Iceberg asks for,
so it is a standard table and not a private format — and the **`ver` column**.

**The ids were the whole story: the same traffic on the same disk costs 63%
less per row.**

## v0.7 — the properties move into the row and shrink 97.3%

The properties had been a table of their own: one row per property, with the
key and the value in columns. v0.7 put them in the event row as **three map
columns** (`props_string` · `props_number` · `props_date`) and deleted the table.

The same 100 million events, the same properties, the same machine. Read the
last row: it is the one that got worse.

| what | the property table | the three maps |
| --- | --- | --- |
| **on disk (DuckDB)** | 13,880,845 B | **375,063 B (−97.3%)** |
| **on disk (ClickHouse)** | 18,849,104 B | **559,022 B (−97.0%)** |
| **the write** | 9.43 s | **8.81 s** |
| a report that filters by a property | 0.6 ms | 6.5 ms |

**Two of the three are wins and one is a loss, and the loss is the known
one**: the property table was narrow, so a filter over it read two columns of
a small table; over the maps it reads the map column of the fact table.

**The percentages in that table are against the EAV property table** — the
same properties in their own table. Measured against ClickHouse's **default
LZ4** shape instead (2,355,659 B), the three maps are **559,022 B, −76.3%**.
Two denominators, two numbers; both are the same round.

The write is also one request instead of two.

**The properties cost 97.3% less on disk and one request less to write, and
they cost you 0.6 ms → 6.5 ms on every report that filters by a property.**

## v0.8 — the vocabulary, then a sort key worth a tenth of the shard

Three changes, all in the data's shape, all measured before they were made:

- **`user_id` → `distinct_id`** — the site owner's own id is stored **as it was sent**, not as a
  hash of it (and Umami's name for it is accepted);
- **`country` / `region` → `region` / `subdivision`** — the geography stops making statements about what a
  place is; the codes are stored as the geolocation database gives them;
- **`has_props` becomes an integer** — which *level* the properties are at (0 none · 1
  event · 2 session · 3 visit), plus a `props_mask` column for the site's own
  acceleration bits.

And then, after the release, the **sort key**: the cold tier's shards were
written `ORDER BY created_at` — the arrival order — and they now carry the key that puts one
visit's rows next to each other.

| what | before | after |
| --- | --- | --- |
| **the Parquet shard** | 19.1 B/row | **17.5 B/row (−8.5%)** |
| **the visits in one piece** | 24.0% | **99.9%** |
| **our DuckDB + cold tier** | 55.7 MB | **50.6 MB (−9.2%)** |

**The key is worth about a tenth of the shard.** **The first row and the third
row are two different things**: the first is the bytes of one Parquet shard,
the third is the whole instance with the cold tier on. All three rows are the
key-change round, but they are measured on different objects — so the two
percentages are not the same measurement and neither one is the other. The
50.8 MB of the four-way comparison is a different round again and is not
comparable with any of them. The rest of that story — including why the same
key is worth 1.6% in DuckDB's own storage — is in [the sort key article](/blog/the-sort-key/).

**The sort key is worth about a tenth of a Parquet shard and puts 99.9% of the
visits in one piece — but that is a different object from the whole instance,
so the two percentages must not be mixed.**

## v0.9 — the reads, not released yet

The cold tier is a trade made on purpose: **about half the storage for slower
queries** — a summary 1.3× slower (87 ms → 114 ms), a top-pages report 2.5×
slower (10 ms → 25 ms). The storage side is won; the query side is not.

**v0.9 is about the reads, and it has not been released** (as of today the
latest release is v0.8.0). The tool it will use is **indexes** — an index is a
structure kept *beside* the data that lets one kind of question be answered
without scanning the whole table, **and it does not change the data by a
single byte**.

**Why indexes and not something else, in one line: the analysis demands
diverge.** You cannot guess in advance what you will ask, so the data cannot
be designed for one particular question (that would freeze a single query into
the data), and every new way of asking gets its own index. **How the data is
stored stays how it is stored.**

**What that means for you:** the panel getting faster has a direction and a
plan, but **there is no timetable and no measured speed-up yet**. **The
numbers you can count on today are still the ones in the table on this page**
— do not take any single version's pair and extrapolate v0.9 from it. **If the
reads are too slow right now**, the thing you can do today is switch to
ClickHouse (a summary 4.3× faster, writes 12× slower) — see [the four storage backends](/blog/why-four-backends/).

**Do not wait for v0.9: it is not released and has no measured speed-up, so
today's trade is the cold tier or ClickHouse, each with its price on it.**

## The whole ledger, one line per version

One row per version, with the number it moved. The middle column is what
changed; the last column is the measurement that version was judged by.

| version | what moved | the number |
| --- | --- | --- |
| **v0.5** | the engine, measured | the disk 8×, the latency 95–238×, the memory 6.6× the other way |
| **v0.5.4** | a file per site | the breakdown query 4.8 → 0.6 ms, the cache 211 → 39 MB |
| **v0.6** | the id layout | the row 44.44 → 16.26 bytes (**−63%**) |
| **v0.7** | the properties into the row | the properties −97.3%, the write 9.43 → 8.81 s, the property filter 0.6 → 6.5 ms (**the loss**) |
| **v0.8** | the vocabulary, then the key | the Parquet shard −8.5%, the instance 55.7 → 50.6 MB (−9.2%) |
| **v0.9** | the reads (indexes) | **not released yet** |

**Every version moved one thing, and every change is on this list**,
**including the loss** — because a version that only lists its wins is not a
measurement.

## The wins came from the shape of the data, not from the engine

Each version's numbers were measured in its own round, on its own fixture —
**the sizes are not comparable across versions, only each version's
before-and-after is.** The method is written up in [the sort key article](/blog/the-sort-key/), and the raw output is
in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder of the public repository, along with the release notes of
each version.

And one thing to carry away from the whole list: **the wins on disk came from
the shape of the data, not from the engine.** The ids were 63%, the properties
were 97.3%, the key was 8.5%. **Swapping the database engine will not save you
any of that — it is what the data looks like that saves it.**

## Measure your own disk today — three commands

This page is about the past, but you can use it for three things today:
**measure your own database, work out which shape your data is in, and decide
whether to wait.**

### One · how heavy my disk really is

- **Look at the files**: the data file is in the instance directory, `sumimi/data.duckdb` by
  default, and the events themselves sit beside it in `sumimi/data.duckdb.sites/` (one file per site).

```bash
du -sh <instance directory>/sumimi/data.duckdb.sites/
```

**That is your row storage.**

- **Turn it into "bytes per page view"**: `sumimi summary <site> --from 365d` gives you a year of page views —
  the **Pageviews** line, not the **Views** one (`sumimi websites` lists the site ids first).
  **Disk ÷ page views = your own "per page view".** The default DuckDB with the
  cold tier on should land near **21 bytes**; **with the cold tier off** it is
  near **50 bytes** — **and the difference is the cold tier not being on**.

```bash
sumimi websites
sumimi summary <site> --from 365d
```

- **Compare it with the numbers on this page**: in the v0.8 shape, **2.44
  million page views is about 50.8 MB** (the DuckDB + cold tier row of the
  four-backend comparison). **If yours is much bigger, it is usually because the
  cold tier is switched off, or because old rows of an older shape are still in
  there.**

### Two · which shape my data is in

- **The event row carries a `ver` column** — since v0.6 it holds the version
  string of the deployment that wrote the row. **To know which shape your data
  grew into, read that column.** It lives in the site's own file under `sumimi/data.duckdb.sites/`, so
  one query over that file answers it for one site.

```sql
SELECT ver, count(*) … GROUP BY ver
```

- **A tier is a choice you make when you measure, not a switch in the product**
  — there is no "I am in the full tier" inside your instance. **What you can see
  is `ver`, which is when your rows were written.**

### Three · what I should decide

- **A tight disk: turn the cold tier on first** (58% off the row storage); see
  "How to turn the cold tier on" in [the four storage
          backends](/blog/why-four-backends/). **That is almost always a better trade
  than changing the engine.**
- **If you intend to filter by a property: remember v0.7's one loss**: the
  property filter goes from 0.6 ms to 6.5 ms (the properties now live in a
  column of the fact table). **If you are not going to filter by properties,
  this does not affect you.**
- **If the reads are too slow, do not wait for v0.9**: it is not released and
  there is no measured speed-up. **What you can do today is switch to
  ClickHouse** (a summary 4.3× faster, writes 12× slower), or turn the cold tier
  on and accept slower reads — **both are trades with the price on them.**
- **If you want to know what each release still owes**: every release note
  carries its own numbers, in the [Releases](https://github.com/sumimi-dev/sumimi/releases) of the public repository.

So: run the three commands today, divide the disk by the page views, and
compare the result with the numbers on this page.

**Run those commands today; if you are far above 21 bytes per page view with
the cold tier on, turn the cold tier on first — 58% off the row storage, and a
far better trade than changing the engine.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
