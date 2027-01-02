---
title: SQLite writes 3.2–4.2× faster than DuckDB but reads 15× slower
description: SQLite hot writes + Parquet history + DuckDB over both: writes 3.2–4.2× faster, six times less memory, and 52.9 MB of history read in 0.03 s.
nav: SQLite + Parquet
date: 2026-12-02
date_label: 2 December 2026
read: 10 min read
lede: **On an instance that is written all the time, the write path is where the time goes —
                but the engine that writes 3.2–4.2× faster reads 15× slower, and that slow side is exactly
                where people are waiting.**
                We built that setup — SQLite hot writes + Parquet history — measured it, and did not put it
                into production. **What you are running today is the landed version of that
                experiment: the cold tier (the layer the history lives in).** Below are the numbers, the two reasons we did not ship
                it, and the three checks you can run on your own instance.
---

- **Who is affected:** you, if your instance writes a lot and reads little — a
  dashboard you open once a day, a report you run from a cron job. For that
  shape the write side is where the time goes, and the write side is the faster
  half of the two engines.
- **Who is not affected:** sites whose panel is read all day — a wallboard, or
  a team watching it while they work — and small sites whose traffic is a steady
  trickle rather than bursts. For the first group the read is what people feel;
  for the second, the difference between 5.3 and 19.6 µs a row is a rounding
  error next to the disk.
- **Where it stands:** we built the setup, measured it, and did not put it
  into production. The idea did land: it is the cold tier you are running today,
  and **the write path is where the remaining knob is**.

## The write is the bill you pay first: SQLite writes 3.2–4.2× faster and holds six times less memory

If your site writes a lot and reads little, or your machine has little memory
and a tight disk, **the write is always the bill you pay first.** We
measured SQLite writing 3.2–4.2× faster than DuckDB while holding six times
less memory under load — and reading 15× slower. Put those two numbers next to
each other and one idea follows naturally.

**The most valuable thing about it was not the mode itself, but the sentence
it gave us: the storage layer can be solved by Parquet-ifying it** — which
later became the cold tier you are running today.

This post covers three things: what that setup looks like, what we measured,
and why we did not put it into production.

**SQLite's bulk load is 4,634 ms against DuckDB's 19,352 ms, and 100 small
batches 24,747 ms against 78,837 ms — the write peak at 20,000/s is 33 MB
against 214 MB.**

## Three rows are the whole design: SQLite writes, a batch job exports Parquet, DuckDB queries both

**Write in SQLite, export to Parquet in a batch job, query both from DuckDB —
`sqlite_scan` over the hot file and `read_parquet` over the history, one query.**

|  | who | what it looks like |
| --- | --- | --- |
| **write** | **SQLite** | the hot days live in SQLite (a row store: fast writes, cheap transactions) |
| **export** | a batch job | the old days leave as **Parquet shards** (a column store: compresses hard, reads fast, standard) |
| **query** | **DuckDB** | one query reads both: SQLite's hot file (`sqlite_scan`) + the Parquet history (`read_parquet`) |

**The direction is the reverse of the obvious one.** It is **not** "a row
engine reading a columnar file" (that road — a SQLite virtual table over
Parquet — we measured and dropped); it is **a columnar engine reading a row
store's file.**

And the reason it could work at all: **DuckDB's SQLite extension is already
in our binary.** `sqlite_scanner` is one of DuckDB 2.0's core extensions, so **nothing to
install, nothing to ship, and the join is one DuckDB query.**

**The join is one DuckDB query: `sqlite_scan` over SQLite's hot file and `read_parquet` over the
Parquet history — `sqlite_scanner` is already in the binary.**

## What we measured: the fastest writer, the cheapest history, and why the export is the checkpoint

**The mechanism is one sentence: the export is the checkpoint.** SQLite is
the fastest writer of the four and the Parquet history is the cheapest half,
and both rest on one sentence — the export is the checkpoint — which takes the
write path from 30 µs/row to 9.5 µs/row in the first round and from 19.6
µs/row to 9.1 µs/row in the second.

### ① SQLite is the fastest writer of the four

The same data, the same machine. This is the *aligned tier* — **the tier is
the measurement setup**: a set of data and a set of knobs that every engine
is given identically, so their numbers can be read side by side. ("Tier" here
means "which measurement configuration", not "a level of service" — there are
three of them across this blog: full, default and aligned.) This is the
aligned one, where the engines were all given the same shape of work:

| engine | the bulk load | 100 small batches | together |
| --- | --- | --- | --- |
| **SQLite** | **4,634 ms** | **24,747 ms** | **29,381 ms** |
| PostgreSQL | 10,966 ms | 57,480 ms | 68,446 ms |
| DuckDB | 19,352 ms | 78,837 ms | 98,189 ms |
| ClickHouse | 30,858 ms | 914,723 ms | 945,581 ms |

**SQLite writes 3.2–4.2× faster than DuckDB** (4.2× on the bulk load, 3.2×
on the small batches), and it holds **six times less memory** under load —
the write peak at 20,000/s is **33 MB against DuckDB's 214 MB**. **The
history is a different row of the same ledger: three years of history on the
disk is 372 MB against DuckDB's 3,086 MB.** **"Push the write down as far as
it goes" — SQLite already had that half.**

**There are two reasons, and neither is about performance — they are about
the shape of the design.**

### ② The history half is the cheapest we have

The same 2,767,665 rows, as Parquet, read by DuckDB:

|  | on the disk | the read |
| --- | --- | --- |
| **DuckDB · `read_parquet`** | **52.9 MB** | **0.03 s** |

**The same 2,767,665 rows as Parquet: 52.9 MB on the disk, read by DuckDB in
0.03 s.**

**And this is where your site may be different — in both directions.**

### ③ The mechanism: **the export *is* the checkpoint**

**A checkpoint is the moment the engine writes its buffered rows out
compressed — today DuckDB pays part of one on every batch; in the mode
SQLite's WAL append pays none.** A **checkpoint** is the moment an engine
takes what it has buffered in memory and writes it out as a finished,
compressed block — the flush that turns loose rows into stored data. **A row
group** is that block: DuckDB stores a column store in chunks of rows (about
122,880 rows each), and each chunk is compressed as a unit. So "compress the
row groups" means "write out the buffered rows, compressed".

**Today**: DuckDB is both the hot store and the query engine, so every batch
pays part of a checkpoint (the write-ahead log reaches 16 MB, then the engine
checkpoints, which compresses the row groups) — **14–30 µs a row.**

**In the mode**: SQLite is the hot store — the write is a WAL append, **no
row groups are compressed** — so it is **5.7 µs a row**, and **exporting
to Parquet *is* the checkpoint** (the rows are compressed into columnar,
append-only shards). **It is a batch job, not on the write path**, so
**the write path never pays the checkpoint's cost at all.**

**The two accounts line up**: the write path goes from **30 µs/row** down
to **5.7 µs/row**, and the checkpoint moves into a batch job at **3.8
µs/row** (measured: sealing 2,767,665 rows into the cold tier took 10.4 s).
**Both roads together come to 9.5 µs/row — less than a third of today's 30
µs/row.**

**One note on the numbers, because they come from two different rounds, and
this is the one place a reader can trip.** The `14–30 µs` and `5.7 µs` in this section
are from the round that measured the mode itself, and the account above is
**that round's 30 → 9.5**. The table of knobs further down is from a
**separate round** that measured the write path on its own (five runs,
median of each), and its account is **19.6 → 9.1**. The same quantity lands
close in both — DuckDB's write at **19.6 µs/row** there, SQLite at
**5.3** — but they are not the same measurement, so do not subtract one
from the other, and do not mix the two rounds' numbers in one sum.

And there is a second consequence, which is the deeper one: **the shards are
Parquet** — real storage, 52.9 MB for 2.77M rows — so **the hot copy is
temporary**, which is what "Parquet as the core storage" means: the space the
hot data takes is temporary, so the write can compress less.

And the reads have **one** path: DuckDB reads both sides in one query, so
**the reports run on one engine from end to end.**

**That setup did not ship. The idea did.**

### And the knobs on DuckDB's side

Every knob on DuckDB's side of the mode, and what it buys per row. **This is
a separate round from the section above** — it measures the write path on its
own, with the same 2,767,665 rows and the product's own write path, five runs
each with the median taken, one process per variant. The unit is
**microseconds per row written**: lower is faster.

| what is being measured | µs/row | what else it did |
| --- | --- | --- |
| **DuckDB as it runs today** (write-ahead log 16 MB, compression on) | 19.6 | every batch pays part of a checkpoint |
| **the same, with the WAL's knob turned** (`checkpoint_threshold` at 256 MB, so the log may grow to 256 MB before it checkpoints) | **14.4** | **27% faster, and 8% smaller on the disk** |
| **the same, with compression turned off** | 19.4 | **the write time does not change at all — and the file is 7.6× bigger** |
| **SQLite instead** (a different store, not a different knob) | 5.3 | the write is just a WAL append |

**Compression is not that account**, and **the knobs only buy 27%** — so
**SQLite is still 3.7× faster** than DuckDB as it runs today (19.6 against
5.3 µs/row), or **2.7× faster** than the WAL knob turned (14.4 against 5.3).
**To get faster you have to move the checkpoint off the write path**, which
is exactly what the export is.

**This one adds two rounds together:** SQLite's write at **5.3 µs/row** is
this round's number and the export's **3.8 µs/row** comes from the round
that measured the export — so the **9.1 µs/row** is an estimate, not one
measurement, against DuckDB's **19.6 µs/row** today. That is the whole
trade: **the two roads together are less than half of today's one.**
**This is the second round's account (19.6 → 9.1); the one in section ③ is
the first round's (30 → 9.5).**

**The mechanism behind both is the same sentence — the export is the
checkpoint.**

## Why we did not put it into production: the checkpoint's dials and SQLite's slow custom queries

**There are two reasons, and neither of them is about performance — they are
about the shape of the design.**

1. **The checkpoint choice matters a lot.** Every knob on DuckDB's side buys
  27% at most, and the export frequency, the hot copy's size and the sealing's
  cost all have to line up. **It is a design with several dials, and each one
  is a decision** — so **in this mode the write performance's headroom is
  eaten by the checkpoint's design.**
2. **SQLite's shortcomings are too obvious for hot data and for custom
  queries.** Its reads are **15× slower** (a summary: 1,714 ms against
  DuckDB's 114 ms), and **that is not fixable with a knob**: indexes cover the
  **regular** queries, but **a custom query is very hard to accelerate with
  indexes** — and **reports *are* custom queries** (any combination of
  filters and groupings). **That is the price of assuming we cannot know in
  advance what people will ask.**

There are two engineering matters on top of those: **the setup has to export
the history to Parquet continuously**, which is not free; and SQLite is **a
single writer** — fine for one collector, not for many, so a deployment
hosting many sites is not obviously this shape. And **the timings are built
on "a lot of data arriving in a short time"**, which the real data flow may
not look like.

**Every DuckDB-side knob buys at most 27%, and SQLite's read is 15× slower
(1,714 ms against 114 ms) — indexes do not accelerate custom queries.**

## The balance is tuned for a panel that is read often and written all the time — your site may not be

This is the fair question, and it deserved an answer. Here it is.

**A read is a person waiting for a page; a write is a visitor nobody waits
for — that asymmetry is why DuckDB is the default.** Every visitor is a
write; the panel is opened a few dozen times a day by a few dozen people. That
is a write-heavy, read-light workload in the sense that matters — but with a
*hard ceiling* on what a read may cost.

**So the trade is: the write path is allowed to be slow, and the read path is
not.** A visitor's event can take 30 µs to write; nobody notices. A panel's
summary cannot take 1,860 ms (the PostgreSQL figure); everybody notices.
**The answer is DuckDB rather than SQLite, and the reason is the read** —
SQLite writes 3.7× faster (against DuckDB as it runs today) and holds six
times less memory, and its read is 15× slower, and on a site where people open
the panel all day long, 15× slower on the read is the one that shows up.

**And here is where your site may be different, in both directions.**

- **If your panel is read rarely and written steadily** — a dashboard you
  check once a day, a report you run from a cron job — then **the 15× barely
  registers**, and the write side's 4× and the six times less memory are the
  whole story. That is the regime this mode was built for, and it is why the
  numbers are good.
- **If your panel is read constantly** — a wallboard, or a team looking at it
  while they work — the read side dominates and DuckDB's advantage widens.
- **If your traffic is a steady trickle rather than bursts**, the write
  timings in this article do not apply to you as written: they were measured
  with a lot of data arriving in a short time. **A small, steady site is not
  obviously a case where either engine is the wrong one** — at that scale the
  difference between 5.3 and 19.6 µs a row is a rounding error next to the disk
  you are reading from.

**One more thing this changes:** the mode needs the export to run on a
schedule, and that schedule is a decision you have to make and keep. Every
write-heavy, read-light site has a natural place to put it — a nightly export
— but a site with a sharp daily cycle does not, and that is a shape problem,
not a tuning problem.

**Today's DuckDB is tuned for a panel that is read often and written all the
time; if your reads are rare, the write side's 4× and the six times less
memory are the whole story, and if your traffic is a steady trickle, neither
engine is obviously the wrong one.**

## What it left behind: the cold tier you are running today

**The idea is the landed version: the hot copy is temporary, the history is
Parquet, the queries run in the columnar engine — and the hot half stayed
DuckDB.**

The experiment is where the sentence came from: **the storage problem can be
solved by Parquet-ifying it.** The hot copy is temporary, the history is
Parquet, and the queries run in the columnar engine — **that is the cold
tier**, and **the hybrid was the road to it.**

**In other words, the DuckDB + Parquet cold tier you use today is the landed
version of that idea** — except the hot half is still DuckDB rather than
SQLite. The experiment did not save you anything by itself; **it turned
"which costs can be deferred" into a rule.**

And SQLite stayed in the product for the thing it was actually good at: **our
management metadata**, plus the observation that it is the **fastest writer
we have** — whatever we build on it.

**The cold tier's own numbers: 2,767,665 rows sealed in 10.4 s at 3.8 µs/row,
52.9 MB of Parquet read in 0.03 s.**

## The limits of these numbers: four rounds, and each comparison holds only inside its own round

The write numbers are one round on one machine (the aligned tier); the memory
numbers are another (the write peak at 20,000/s is 33 MB against 214 MB; the
three years of history on the disk is 372 MB against 3,086 MB); the export
cost is a third (sealing 2,767,665 rows in 10.4 s); and the table of knobs is
a fourth (five runs, median of each). **Each comparison is inside its own
round.** That is why the write path appears at `14–30 µs` in one section and at `19.6 µs`
in another: the same quantity, two different measurements, close but not
identical.

The method is written out in this article; the raw output is in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder
of the public repository.

**Four rounds: the write numbers (aligned tier), the memory numbers
(20,000/s), the export cost (10.4 s) and the knob table (five runs, median of
each) — do not subtract one from another.**

## What you can check yourself: three checks on your own instance

The mechanism in this article is about one thing you can look at on your own
installation: **does your write path pay a fixed cost on every batch?**

### 1 · Which shape is your hot store, and is it a row store or a column store?

**The check:** `sumimi config` prints the whole resolved configuration as one multi-line
dump — the backend, the retention window and `cold_interval_secs` are all in there. A default
DuckDB install has the instance directory `sumimi/` and one file in it, `sumimi/data.duckdb`; with
the cold tier on there is a directory of Parquet shards beside it (`sumimi/data.duckdb.cold/`).
Either way the hot copy is temporary and the history is Parquet — **which is
this article's idea, already landed.**

```bash
sumimi config
# the backend, the retention window and cold_interval_secs,
# in one multi-line dump
```

### 2 · Does every write flush on its own?

**The check:** look at how often your collector flushes. `SUMIMI_FLUSH_INTERVAL_SECS` and `SUMIMI_MAX_BATCH` in the
environment file set it. **Where that file is depends on how you run
Sumimi**: under systemd it is the unit's `EnvironmentFile=` line — the shipped deployment
points it at `/etc/sumimi/sumimi.env` — and under Docker Compose it is the service's `environment:` block.
**The mechanism here says that the cost of a write is partly a fixed
per-batch cost** — the engine's own flush of what it has buffered. If your
batches are very small, you pay that fixed cost very often. That is the knob
this article is really about, and it is worth measuring on your own traffic
before you change anything else.

### 3 · What is your read/write ratio, in numbers?

**The check:** two numbers from your own panel:

- **the writes** — the events per day, or the requests per second your
  collector handles. Run `sumimi summary <website-id> --from 7d` against a copy of the database and it gives you the
  visits; **the events are not in the main file** — they are in the site's own
  file under `sumimi/data.duckdb.sites/` (`s_<id>_<hash>.duckdb`), so pick that file and count its rows.
- **the reads** — how many people open the panel, and how often. This one is
  not in the product, because the product cannot see it. Count it yourself: the
  panel's own access log, or the reverse proxy's.

```bash
sumimi summary <website-id> --from 7d
# run it against a copy of the database;
# the events are counted in sumimi/data.duckdb.sites/s_<id>_<hash>.duckdb
```

**Your read/write ratio decides which side to fix; if the writes dominate,
the knob is `SUMIMI_FLUSH_INTERVAL_SECS` and `SUMIMI_MAX_BATCH`.** If your reads are rare compared to your writes — a
dashboard you check once a day, a report from a cron job — then **the write
side is where the time goes, and the 4× and the six times less memory are
worth having.** If your panel is open all day, then the read is what people
feel, and that is what today's setup is tuned for. **Neither of those two
answers needs the hybrid setup.**

**One thing to check before you trust any of it:** the timings in this
article were measured with a lot of data arriving in a short time. **Measure
yours with your own traffic** before you conclude that the write path is your
problem. The [CLI reference](/cli/) has the commands; [the four backends](/blog/why-four-backends/) has the per-backend numbers, if what
you need is to change the engine rather than the shape.

**On your own instance:** run the three checks above — start with `sumimi config`, then
count your events against a copy of the database, then count your panel opens
in the panel's own access log or the reverse proxy's. **That ratio tells you
which side to fix, and the knob is on the write path.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.