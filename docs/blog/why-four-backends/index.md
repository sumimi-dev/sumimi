---
title: Same rows, four databases: DuckDB needs 21.9× less disk than PostgreSQL
description: The same rows in four engines: 50.8 MB against 1,110.6 MB on disk (21.9×), a summary 4.3× faster against 15× slower. What each backend costs.
nav: The four backends
date: 2026-12-02
date_label: 2 December 2026
read: 10 min read
lede: **The same rows fit in 50.8 MB on DuckDB and take 1,110.6 MB on PostgreSQL — 21.9× the disk — so the backend you pick decides what storage costs you and how fast your panel answers, not what your code looks like.** Sumimi ships four backends: one default, three for when you have a reason. 
---

## Who this is for, and what it decides

You are here because you have to pick a backend, or because you want to know
whether the one you are running is the right one. Both questions have the same
answer, and the answer is in the numbers below.

- **Who is affected** — anyone running Sumimi on a small VPS whose disk is
  tight, or whose panel takes a moment to open in the morning. The backend
  decides the disk bill and the read time.
- **Who is not affected** — a site with light traffic and disk to spare: the
  default DuckDB backend answers in milliseconds and the cold tier (the layer
  the history lives in) is already on, so nothing here needs changing.
- **Where it stands** — DuckDB is the default and the cold tier is on by
  default, so a fresh install already keeps the history at the small size. The
  other three exist for a reason, and moving between the four is not a rewrite.

**For most sites the default is the right answer; the rest of this post is
for the people whose disk or whose panel says otherwise.**

## Four words to know first

Four words in this post catch people out the first time. Here they are, once:

- **The cold tier** — the layer where the older history is stored as Parquet
  shards (a Parquet shard is one file in the Parquet format). **The hot tier**
  is the recent days, living in one DuckDB file. **The cold tier is on by
  default** — the days that are due become shards, so a default install keeps
  the history at the small size.
- **A tier** — which configuration and dataset a measurement was taken with.
  The numbers in this post come from **one round** (one round = the same rows,
  the same machine, the same configuration, measured once); "full", "default"
  and "aligned" are three different configurations, and **they are not
  comparable with each other**.
- **Small batches / 100 small batches** — a way of writing that imitates real
  traffic: **the same batch of events split into 100 small writes**. That is
  what your site looks like when it is being visited (a burst of traffic
  arrives, one write lands), not one bulk load of a million rows.
- **The conformance tests** — the tests where each backend runs the same
  reports and the answers are compared field by field **against the truth**,
  which the dataset computes for itself in plain Rust. **Each backend is
  compared with that truth on its own, not with the other backends** — a test
  that only compared two backends would prove they agree, and both could be
  wrong the same way. So "changing the backend is not a rewrite" is measured,
  not asserted.
Those four words are enough to read every number in this post correctly —
including which two numbers you are allowed to compare.

## Your box is small, your disk is tight, and the panel has to be fast

Your VPS is small, your disk is tight, your dashboard has to be fast — and
when all three of those are true at once, so **pick the one whose cost you
can afford.** That is why Sumimi ships four backends: **one default, three
for when you have a reason.**

All four store **the same tables**, run **the same reports** and answer
with **the same numbers** (the conformance tests compare each of them, field
by field, against the truth the dataset computes for itself in plain Rust). So
changing backend is not a rewrite — it is another engine reading the same
rows.

This post gives each backend its scenario, its cost, and the point at which
switching is worth it. Every number here was measured; the method and the
limits of the numbers are at the end. **All four answer the same questions
with the same numbers, so the choice is about cost, not about correctness.**

## The same rows, four backends

Every line of the table below holds **the same rows: 999,890 visits,
2,439,233 page views, 2,767,665 event rows**. "On the disk" is the total
bytes; **"per view" is that divided by the page views** — not by the visits,
and a visit is not a page view (about 2.44 page views per visit in this round,
so multiplying by your visit count instead would over-estimate by 2.44×). The
two write columns are how long the same rows took to load; the last two are
how long a summary and a top-pages report took to answer. **Bold marks the
best value in that column.** This round, one machine:

|  | on the disk | per page view | bulk write | 100 small batches | summary | top pages |
| --- | --- | --- | --- | --- | --- | --- |
| **our DuckDB + Parquet cold tier** | **50.8 MB** | **21 B** | 35.1 s | 88.1 s | 114 ms | 25 ms |
| our ClickHouse | 65.7 MB | 27 B | 43.1 s | 1,025.2 s | 20 ms | 19 ms |
| our DuckDB (hot tier only) | 121.4 MB | 50 B | 20.6 s | 98.2 s | 87 ms | **10 ms** |
| plausible CE (ClickHouse) | 92.3 MB | 38 B | 26.6 s | 889.5 s | **17 ms** | 17 ms |
| **our SQLite** | 1,072.0 MB | 439 B | **4.9 s** | **23.7 s** | 1,714 ms | 470 ms |
| our PostgreSQL | 1,110.6 MB | 455 B | 11.0 s | 58.3 s | 1,860 ms | 295 ms |
| umami v3 (PostgreSQL) | 3,406.0 MB | 1,396 B | 87.1 s | 112.2 s | 996 ms | 1,995 ms |

Read two columns of that table first: **"per page view" is what the disk
costs you, and "100 small batches" is what the product feels like.** Fitting
the site on the disk and answering instantly are two different things — you
can save one, but you cannot save both.

And the two write columns, because they are the easiest to misread. **"Bulk
write" is how long one bulk load of the rows took.** **"100 small batches"
is how long the same rows took when split into 100 small writes, all 100 of
them together** — not how long one write took, and not one write per hundred.
**The 1,025 seconds is the total for ClickHouse's 100 writes**, which
averages about 10 seconds each. Both write columns were measured in the
**same round**, so they can be compared.

The four backends in one line each:

- **DuckDB** — the default. One file, no server to run, and the smallest on
  the disk.
- **ClickHouse** — where to go when the site has grown and reads are the pain:
  smaller on the disk, and a summary that answers **4.3× faster** (though its
  top-pages report is **1.9× slower** than DuckDB's).
- **PostgreSQL** — for when you already run a cluster, so you do not have to
  install a second database.
- **SQLite** — for when you want an ordinary database file that other tools
  can open; it also holds our management metadata.

**DuckDB + cold tier is 50.8 MB (21 B a page view) against 1,110.6 MB on our
PostgreSQL (455 B) and 3,406.0 MB on umami v3 (1,396 B).**

## DuckDB: the default

**One file, no server to run.** Installing it gives you an executable and a
directory: no database process to babysit, no port to open, no connection
string to configure. **SQLite writes faster**: 100 small batches take 23.7
seconds against DuckDB's 88 and ClickHouse's 1,025 — and that column is what
decides whether the product feels slow while your site is being visited.

**It is also the smallest on the disk.** The same 2,439,233 page views cost
121.4 MB (50 B per page view) with the hot tier alone; turn the cold tier on,
seal the older days into Parquet, and it is **50.8 MB (21 B per page view)**
— 58% less. The price is the read: a summary goes from 87 ms to 114 ms (1.3×
slower), top pages from 10 ms to 25 ms (2.5× slower). **That is half the disk
for slower queries**, and on a tight disk that is usually a good trade.

**Its cost is memory, and that bill shows up where you can see it**:
DuckDB's memory grows with the range of an aggregate, so the limit is set to
half of the machine's memory (`SUMIMI_DUCKDB_MEMORY_LIMIT` — 256 MB on a 512 MB box). With the limit
set, **a query that does not fit is usually slow, not fatal** — DuckDB
spills to disk and answers anyway; only the long report at the edge is
refused.

**When to move away:** the disk is not your problem but "the panel takes a
moment to open" is — and a summary that answers 4.3× faster is ClickHouse's
job, which is the next section.

**DuckDB is the default because it is the cheapest on disk and the fastest
while traffic arrives; the other three are here for the sites where one of
those two stops being enough.**

## How the cold tier runs

**`SUMIMI_COLD_INTERVAL_SECS=3600` seals the due days into Parquet shards every hour and `SUMIMI_COLD_GRACE_DAYS=2` keeps two
days open; set the first to `0` and the rows stay in the hot file.** A
default install already keeps the history at the small size: the tier is
sealed every hour, and the days that are due become Parquet shards. Set the
variable to `0` and the sealing job never starts — the disk is the bigger one:

| Environment variable | Default | What it is |
| --- | --- | --- |
| `SUMIMI_COLD_INTERVAL_SECS` | `3600` (on) | **How often the tier is sealed.** Every hour the days that are due become Parquet shards, and once a shard has been read back and checked, those days' rows are deleted from the hot tier. Set it to `0` and the tier never runs. |
| `SUMIMI_COLD_GRACE_DAYS` | `2` | How many days stay open before they are sealed (two by default). The rows carry the client's clock, so a row of "yesterday" can turn up today; leaving the day open keeps those rows in the hot tier so no report misses them. |
| `SUMIMI_COLD_SOURCE` | `local` | Where the shards live: `local` (the default, beside the data file) or `remote` (in an object store, with `SUMIMI_COLD_URL`). |

To change it, set `SUMIMI_COLD_INTERVAL_SECS` to `0` in the service process and restart it. **Put it
where the service reads its environment** — in a systemd unit that is a `Environment=SUMIMI_COLD_INTERVAL_SECS=0`
line under `[Service]`; in a compose file it is the `environment:` key of the service:

```ini
[Service]
Environment=SUMIMI_COLD_INTERVAL_SECS=0
```

```yaml
environment:
  SUMIMI_COLD_INTERVAL_SECS: "0"
```

**Then restart the service** — the setting is read at start-up, so editing
the file alone does nothing. **It is a background job, not a command** —
there is nothing to remember to run, and the data does not wait for you. Once
it is on: the older days become Parquet shards, those days' rows leave the hot
tier, and **the reports keep reading both sides together** — no row is lost
and none is counted twice.

The shards land beside the data file, in `sumimi/data.duckdb.cold/v20/<site>/part=YYYY-MM-DD/` — **one directory per site per
day**, under the schema version (`v20` today). The site directory and the day
are both part of the path, so a query that only wants a few days does not have
to walk the others.

One honest word: **reads get slower with the cold tier on** — a summary goes
from 87 ms to 114 ms, top pages from 10 ms to 25 ms (**both from that same
round of the table above**). A tight disk wants it on; a panel that has to be
fast wants it off. It is a trade you make for your own situation.

**With the cold tier on, DuckDB is 50.8 MB and a 114 ms summary; without it,
121.4 MB and 87 ms — disk and read trade against each other.**

## Your traffic, turned into disk

The "per page view" column is there so you can work this out: **a day's page
views × the bytes per page view × 365**. The table below uses the measured
bytes per page view (**this round is the one with 999,890 visits, 2,439,233
page views and 2,767,665 event rows**), on the default backend:

| Your page views a day | About this much disk a year (cold tier off) | About this much disk a year (cold tier on) |
| --- | --- | --- |
| **100** | **about 1.7 MB** | **about 0.73 MB** |
| **10 000** | **about 174 MB** | **about 73 MB** |

*(These are MiB; the 1.8 MB and 77 MB in the other articles are the same
numbers in MB.)*

That is **the rows themselves** — no indexes, no SQLite management metadata,
no log, and none of the custom events you write yourself. Your dashboard
already holds the number of page views you have; multiply it and that is your
year. **A 40 GB disk, at 50 bytes a page view, carries about 2.2 million page
views a day** (800 million a year) **with the cold tier off**, and about
**5.2 million a day** with it on.

**At 10 000 page views a day that is 174 MB a year with the cold tier off and
73 MB with it on; a 40 GB disk then carries about 2.2 million page views a
day, or 5.2 million with the cold tier on.**

## ClickHouse: the fast one

**Read "per page view" and "100 small batches" together: DuckDB + cold tier
21 B and 88.1 s, ClickHouse 27 B and 1,025.2 s, our PostgreSQL 455 B and 58.3
s.** The summary answers 4.3× faster: 20 ms against DuckDB's hot tier's 87
ms. **But the top-pages report is the other way round** — 19 ms against
DuckDB's 10 ms, so on that one report ClickHouse is **1.9× slower**. If your
site has grown until "opening the dashboard in the morning takes a few
seconds" is true, this is the tier for you.

**But the price of getting there is real**: small batches take **1,025
seconds against DuckDB's 88** (12× slower), and the bulk write 43.1 s against
20.6 s. **In other words, ClickHouse trades writes for reads.** The faster
it reads, the more the write bill costs — and the write is the one every
visitor pays.

**When to switch:** your site is big enough that query time starts to be
felt, and the write volume is not yet big enough to make 1,025 seconds a
problem. **The other way round — high writes, low reads** (a campaign that
brings a burst of visits, but a dashboard you open once a day) **means
staying on DuckDB is the cheaper choice.**

**A summary in 20 ms against DuckDB's 87 ms, but 100 small batches take
1,025.2 s against 88.1 s — and the write is the one every visitor pays.**

## PostgreSQL: because you already have one

**It is here for one reason: your cluster is already running.** Asking
somebody to install a second database because ours is nicer is a bad trade —
one more process to babysit, one more thing to back up, one more component
that can wake up at 3 a.m. and be down.

**But the numbers say what it costs:** our PostgreSQL backend is 1,110.6 MB
against our DuckDB tier's 50.8 MB, so **21.9× the storage**; and the reads
are 16× slower (a summary in 1,860 ms against 114 ms).

**That gap is the columnar dividend, and it comes from one property:
append-only data.** In a row store every row carries its own overhead
(header, null bitmap, alignment), and the same value repeated in a column is
stored again and again. In a column store the repetition is what the
compressor eats.**An event table is append-only by nature**, so **the
flexibility of a general-purpose engine is not something we use, and we pay
for it anyway.** **When to use it:** you already run a PostgreSQL, and "one
fewer component" matters more to you than "21.9× less disk". If your disk is
tight, **that 21.9× is the whole trade** — the same 2.44 million page views,
**1.1 GB where DuckDB needs 50.8 MB**.

**1,110.6 MB against 50.8 MB for the same rows, and a summary in 1,860 ms
against 114 ms — one fewer component is all the 21.9× buys.**

## SQLite: an ordinary file, and the price is on the read side

**It holds our own management metadata** (accounts, site configuration) and
it is also **the fastest writer of the four**: 4.9 s for the bulk load, 23.7
s for the small batches — first on both counts.

The per-row numbers say the same thing. The table below puts the write and the
memory side by side: **SQLite on the left, DuckDB on the right**.

|  | the write | the peak memory under load |
| --- | --- | --- |
| **SQLite** | **5.3 µs/row** | **33 MB** |
| DuckDB | 19.6 µs/row | 214 MB |

**5.3 µs/row against DuckDB's 19.6, and 33 MB of peak under load against 214
MB.**

**And its weak side is the read: a summary in 1,714 ms against DuckDB's 114
ms, 15× slower.** That is the whole trade — an ordinary file in exchange for
reads that are 15× slower. And **it is not something a knob fixes**: indexes
cover the regular queries, but a report is a custom query (any combination of
filters and groupings), and that is very hard to accelerate with an index.

**When to use it:** you want an ordinary database file that any tool can
open, or your machine has little memory and a lot of writes — SQLite holds 33
MB under load where DuckDB holds 214 MB. **Read-heavy means DuckDB;
write-heavy and read-rarely, with a slower panel you can live with, means
SQLite.**

**Two numbers, and the one to remember first:**
>
> **If your disk is tight, read the "per page view" column, not the "summary"
> column** — because a slow read is one extra second each time you open the
> panel, while the disk is money you have already spent and that never shrinks
> back.

**4.9 s for the bulk load and 23.7 s for the small batches, first on both
counts — and a summary in 1,714 ms against DuckDB's 114 ms.**

## One more setup we tried and did not ship

Put SQLite's write and memory numbers next to each other and one idea follows
naturally: **what if the writes go to a row store and the reads go to a
columnar one** — the hot days live in SQLite (fast writes), the older days
are exported as Parquet (columnar, compressed hard, a standard format), and
the queries run in DuckDB over both. **We built that experiment, measured it,
and it did not pay off, so it did not ship** — [SQLite hot writes + Parquet history](/blog/sumimi-lite/) has the three numbers
(writes 3.2–4.2× faster · six times less memory · the history 52.9 MB read in
0.03 s) and the two reasons it was dropped. **But the sentence "the storage
can be solved by Parquet-ifying it" came out of it — and that became the cold
tier**: the DuckDB + Parquet cold tier you are using is the landed version of
that idea, except the hot half is still DuckDB rather than SQLite.

**The experiment's sentence — the storage problem can be solved by
Parquet-ifying it — became the cold tier: 52.9 MB of Parquet read in 0.03
s.**

## How to choose: one table

**Each row is a decision with numbers attached: 21 B and 114 ms for DuckDB +
cold tier, 27 B and 20 ms for ClickHouse, 1,396 B and 996 ms for umami v3.**
Find yourself in one of the rows:

| backend | when to use it | what it costs you |
| --- | --- | --- |
| **DuckDB** | **The default. A tight disk, fast small batches, no extra database to run** | the summary is 5.7× slower than ClickHouse's with the cold tier on (114 ms against 20 ms); with the cold tier off it is 4.3× (87 ms); memory grows with the range of an aggregate, so the limit has to be set |
| **ClickHouse** | when the site has grown and **reads** are the pain (tens of millions of rows) | small batches 12× slower (1,025 s against 88 s) — it trades writes for reads |
| **PostgreSQL** | **you already run a cluster**, and one fewer component beats 21.9× less disk | **21.9× the storage** of our DuckDB tier (1,110.6 MB against 50.8 MB) · reads 16× slower than DuckDB's (a summary in 1,860 ms against 114 ms) |
| **SQLite** | you want an **ordinary database file**; or many writes and few reads, and a slower panel is acceptable | reads 15× slower (a summary in 1,714 ms against 114 ms) · indexes cannot save a custom query |

**Switching backends is itself cheap.** All four store the same tables and
run the same reports (the conformance tests hold each of them to the same
truth, field by field), and the cold tier's Parquet shards are a standard
format that either engine reads. **So "start on DuckDB, move to ClickHouse
when the reads start to hurt" is an ordinary path, not a rebuild.**

**Find your row, take its number, and you have your answer.**

## What you can take away

1. **DuckDB is the default.** One file, no server, the smallest on the disk —
  most sites need nothing else.
2. **The signal to switch is "the reads are slow", not "the disk is full".** If
  the disk is full, the cold tier is the answer (58% less off the row storage) —
  **it is on by default** — `SUMIMI_COLD_INTERVAL_SECS=3600`; set `SUMIMI_COLD_INTERVAL_SECS=0` to turn it off. That is usually
  enough; ClickHouse is for when the queries really start to be felt.
3. **PostgreSQL's 21.9× is the whole trade, not a defect** — what it buys you
  is not having to run a second database. Whether that is worth it depends on
  how tight your disk is.
4. **SQLite's cost is on the read side, not the write side.** It is the fastest
  writer and the smallest in memory, but the reports read 15× slower, and that
  cannot be tuned away.

**Switch on the signal "the reads are slow", not "the disk is full": the disk
is fixed by `SUMIMI_COLD_INTERVAL_SECS`, which is already on.**

## The limits of these numbers

The four-backend table is **one round on one machine**: 999,890 visits,
2,439,233 page views, 2,767,665 rows. The write numbers come from a second
round and the memory numbers from a third (three years of history, 20,000/s).
**Each comparison is inside its own round**, and the rounds are not
interchangeable — so do not compare a number from one column against a number
from another.

The method is written out in this article; the raw output is in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder
of the public repository.

**The write numbers are a second round and the memory numbers a third (three
years of history, 20,000/s) — do not compare across columns.**

## What you can check yourself, and what to do today

The thing to take from this post is **measuring your own database**. Here
are three parts: how to tell which case you are in, what to measure with, and
what decision the measurement should lead to.

**Start with the disk today: if `du -sh` says you are near the limit, the cold
tier is already on and you are done — if the pain is the panel, measure your
write volume before you think about ClickHouse.**

### One · how I know which case I am in

- **Which backend I run** — the fastest way is to look at how the service was
  started: `--backend duckdb` (the default), `--backend sqlite`, `--backend postgres` and `--backend clickhouse` are the four. If you do not
  remember the flag, look at the environment the process runs with: `SUMIMI_BACKEND` holds
  the same choice, and it defaults to `duckdb`. Check `sumimi serve --help` and the [install guide](/install/).
- **Whether my cold tier is on** — look at `SUMIMI_COLD_INTERVAL_SECS`: **set to `0` means it is
  off**; left unset it takes the default `3600`, which is on.
- **How heavy my data is** — the data file lives in your instance directory,
  `sumimi/data.duckdb` by default, and the events themselves sit beside it in `sumimi/data.duckdb.sites/` (one file per
  site). `du -sh` that directory and you have the answer.

### Two · what to measure with

- **How many page views you have**: `sumimi summary <site> --from 365d` (`sumimi websites` lists the site ids first) — the
  **Pageviews** line, not the **Views** one (a view is a visit; a page view
  is a page). That page-view count times 50 bytes is your year of disk — or
  times 21 with the cold tier on.
- **What is really on the disk**: `du -sh <instance directory>/sumimi/data.duckdb.sites/`. **With the cold tier on, the Parquet
  shards are in another directory** (`sumimi/data.duckdb.cold/`) — that one counts too.
- **How fast your panel is**: the time `sumimi summary <site> --from 90d` takes is the read time of that
  report. Compare it with the 87 ms (hot tier only) and 114 ms (hot + cold) in
  this post.
- **Whether you will fill the disk**: that page-view count ÷ 365 = your page
  views a day; times 50 (or 21) bytes times 365 = your year. That is the
  arithmetic of the table above.

### Three · what I should decide

- **A tight disk: the cold tier is the answer.** It is on by default — set `SUMIMI_COLD_INTERVAL_SECS=3600`
  and restart the service if you want to be explicit: 58% off the row storage,
  with nothing to change. **That is not a backend change, it is one environment
  variable.**
- **A slow panel: only then consider ClickHouse**, and check your write volume
  first: ClickHouse's small batches are 12× slower, trading writes for reads.
- **How long to keep: `SUMIMI_RETENTION_DAYS`** (default `0`, which means keep forever). Set it to
  a number of days and `sumimi prune` deletes what is older. **It only sets the default
  for sites created afterwards** — an existing site keeps the window in its own
  column, and that one can only be changed in the panel. Read it with `SELECT id, retention_days FROM website`. **No
  retention window means your data only grows** — set one, and `sumimi prune` takes the
  rows out of both tiers.

Run these today, in this order, and the numbers are yours rather than ours:

```bash
sumimi websites
sumimi summary <site> --from 365d
sumimi summary <site> --from 90d
du -sh <instance directory>/sumimi/data.duckdb.sites/
```

The retention window is read straight out of the database:

```sql
SELECT id, retention_days FROM website;
```

**`du -sh <instance>/sumimi/data.duckdb.sites/` first; then `sumimi summary <site> --from 90d` for the read time — 87 ms hot, 114 ms with the cold
tier.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.