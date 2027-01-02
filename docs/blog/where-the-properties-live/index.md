---
title: Inlining your event properties shrinks their storage by 97% — the EAV table wins every read, loses on disk, and is second on the write
description: Three ways to store event properties, measured on 1,000,000 events: inlined properties take 97% less disk, the EAV table wins every read, a NULL map is 33% faster.
nav: Where the properties live
date: 2026-12-03
date_label: 3 December 2026
read: 13 min read
lede: **Event properties stored inline in the event row take 97% less disk than a
                separate EAV table and write faster — but the EAV table wins every read, so the
                right shape depends on whether your disk or your query memory is the tight
                one.**
                Where your properties live decides three things at once: how much of the disk they
                take, how long a write takes, and whether a read has to join. Below, all three
                shapes — the EAV table, map columns, parallel arrays — measured on the same
                1,000,000 events and 690,000 property rows, plus the three map types and the flag
                column that has to stand alone.
---

- **Who is affected** — you, if your event properties live in their own table
  and your disk or your query memory is the tight one: inline takes 97% less
  space on disk and writes faster.
- **Who is not affected** — you, if the disk is roomy and you want the fastest
  reads: the EAV table wins all seven read questions we measured, and there is
  nothing to change.
- **Where it stands** — all three shapes were measured on the same 1,000,000
  events and 690,000 property rows, on the product's DuckDB 2.0 with a 128 MB
  limit, two threads and the median of 3×5 runs; the last section hands you
  three checks that name your own case.

A site's own events carry properties: the plan a visitor is on, the price of
the thing they added to the cart, the variant they picked. **Where those live
is one decision, and it is the decision that keeps a collector's memory from
exploding.**

There are three shapes worth comparing, and they are genuinely different:

- **the EAV table** — one row per property, with the key, the value and the
  value's type in columns;
- **map columns** — the properties inline in the event row, as one `MAP` per
  value type;
- **parallel arrays** — the properties inline in the event row, as a `key[]` array
  next to a `value[]` array.

This article measures all three on the same 1,000,000 events, and then covers
two things that come out of the choice: the three map types, and the flag
column that has to stand alone. If you are designing an analytics schema, the
numbers here are the ones to argue with.

## The four lines every candidate was measured against

1. **A query must not blow the memory, and a spill must not turn into a slow
  query.**
2. **Writing must not be slow** — the collector is mostly writing.
3. **The disk must not be big.** The hot tier (the layer new rows land in) does
  not matter much; **the cold tier (the layer the history lives in) does** —
  that is the cost.
4. **A flag that will be filtered on must be its own column, with a small range
  of values.** ("The range of values a column can take" — a flag column with
  three possible values has a small range; one that can be any string does not.)

**Reading is not one of the four lines — even though the EAV table wins every
read we measured.** Here is the whole truth in one paragraph. **EAV wins the
reads outright**, and the gap is large: an order of magnitude on some of the
seven questions. **And it still loses the decision**, because a read is not
what you are sizing for and not what you are paying for. The disk is what you
pay for, and the join's memory is what breaks your queries; neither is a read.
So the criterion for choosing EAV over the inline shapes is **not "it reads
faster"** — it wins that, and it still loses. The criterion is **whether you
can afford the disk and the join**: if the disk is tight, or if the join is
what blows up your query memory, the inline shapes win even though every read
gets slower.

Here is the reasoning, spelled out. **Nobody can enumerate the reports a
product will be asked for.** The filters a user clicks, the groupings they
ask for, the properties they will want to slice by — that list is not knowable
in advance, and a storage shape designed for one particular report freezes
that report into the data while the next one still has nowhere to go. So we
did not design the shape for any read. What we did instead is keep the storage
fixed — a wide table with the properties inline — and put the reads in a
**second layer** — a layer of views and aggregates derived on top of the
fact table, which can be added later without touching how the data is stored.

**So the question is: which five questions will you actually ask?** Go and
write them down: the five reports your panel runs most, the five filters you
actually use, the five properties you slice by. That list is finite, and it is
yours. Those are the reads your second layer has to serve. The measurement
below tells you what the base shape costs for each kind of read, so you can
see whether the gap matters at your scale.

**What that list looks like in practice.** For a small shop, the five
pages might be `/`, `/pricing`, `/cart`, `/checkout` and `/thank-you`; the five filters might be `country`, `device`,
`referrer`, `plan` and a date range; and the five properties might be `price`, `plan`, `variant`,
`coupon` and `order_id`. Write your own five of each — the point is not the ones above,
it is that the list is short enough to write down.

Everything below is measured against 1, 2 and 3.

**Choose the shape by what you pay for — the disk and the join's memory — and
write down the five questions you will actually ask.**

## The EAV table wins every read and loses everything else

The EAV table has one great property: **it is narrow.** A filter that reads
one property value reads two columns of a small table, and it wins every read
question we measured. **All seven rows below are from one round** —
1,000,000 events, 690,000 property rows, the product's DuckDB 2.0, a 128 MB
limit, two threads, the median of 3×5 runs:

| question (ms) | **EAV** | map | arrays |
| --- | --- | --- | --- |
| filter by a property value, count | **0.6** | 6.5 | 6.5 |
| filter by a property value, aggregate | **0.6** | 8.6 | 7.4 |
| filter by a property value, then take the event table's columns | **3.1** | 6.8 | 6.9 |
| the property report (every property, by key) | **1.4** | 12.5 | 12.2 |
| one page of events with their properties (our API) | **3.5** | 9.0 | **11.6** |
| filter by a property value, plus the `has_props` flag | **0.6** | 4.7 | **3.6** |
| a whole page read (our API's two questions) | **6.9** | 8.4 | **12.7** |

Read it row by row: **on all seven questions the EAV table is the fastest
column**, sometimes by an order of magnitude.

And it has three prices:

1. **It is a second table**, so there is a join, and a join's memory is the
  thing we were trying to protect: at 4 million rows the EAV join peaked at
  **133.2 MiB** in the process, against **39.0 MiB** for the same question
  without the join. (The 128 MB limit and the 1 GB limit were equally fast — 50
  ms — so the peak went past the 128 MB line, and the spill did not make it
  slower.)
2. **It is written twice** — the event row *and* the property row.
3. **It is big**: the properties' part is **13,880,845 B** against **375,063
  B** for the same properties in three map columns — **97% smaller**.

**At 4 million rows the EAV join peaked at 133.2 MiB against 39.0 MiB without
the join — and it is written twice, the event row and the property row.**

**It was not thrown away.** The EAV table stays as a **view to be derived
later** (which is what umami does with `event_data_pivot_mv`) — except that ours would have to
**keep the types**, which umami's does not.

**The EAV table wins all seven reads and still loses: 13,880,845 B against
375,063 B on disk, and a join that peaked at 133.2 MiB against 39.0 MiB
without one.**

## On the disk the map and the arrays tie; on the write the map wins

Three candidates, measured on 1,000,000 events and 690,000 property rows (our
DuckDB 2.0, a 128 MB limit, two threads, median of 3×5 runs).

**On the disk** (the properties' part, Parquet with ZSTD):

| shape | bytes |
| --- | --- |
| **the EAV table** | **13,880,845** |
| three map columns | 375,063 (+ 146,852 of offsets and validity) |
| six parallel arrays | 375,011 (+ 147,041) |

The three rows hold the properties' part of each candidate. The arrays and the
map are the same on the disk, and both are **97% smaller than the EAV
table**.

**The 97% is the offsets-excluded figure.** It is computed against the
375,063 B of the map's own values, not against the 375,063 B plus the 146,852
B of offsets and validity the table lists in brackets. Those offsets are the
per-list bookkeeping — where each list starts and which entries are valid —
and they are part of the file, but they are not part of the properties'
values. **If you count the offsets too, the map is 375,063 + 146,852 =
521,915 B against 13,880,845 B, which is 96.2% smaller rather than 97%.**

**"I only have one or two property values, and a few hundred events a month —
is this worth designing for?"** Short answer: **the size saving is not the
point at your scale; the shape is.** On the numbers above, the whole
difference between the EAV table and the map columns is **13.9 MB against 375
KB** — on a few hundred events that is a few kilobytes, and it does not
matter.

What still matters at your scale is the **third row of the semantics table
further down**: a separate properties table means a **join** on every read,
and a join is where the memory goes. Even with a few hundred rows, the join is
something you have to think about every time you write a report — and the
shape that avoids it (the properties inline in the event row) is the shape
that also happens to be the cheap one. **So: inline the properties, do not
build the second table, and do not spend any more time on it than that.** The
one thing to decide is how many types: if your properties are all strings
today, one string map is fine; add the number map the day you write a report
that compares a price against a number.

**On the write** (the product's write path, 1,000,000 events + 450,000
properties). An **appender** is DuckDB's write channel: you open one, push
rows into it, and close it. Two appenders means two channels open at once,
which means two sets of rows being written rather than one:

|  | time | peak RSS | the hot tier file |
| --- | --- | --- | --- |
| **EAV** (two appenders) | 9.43 s | 355.7 MiB | 14,692,352 B |
| map (empty map) | 13.17 s | 369.3 MiB | 9,711,616 B |
| **map (NULL)** | **8.82 s** | 384.7 MiB | 10,498,048 B |
| **arrays (six columns)** | 10.98 s | 406.0 MiB | 10,235,904 B |

The fastest row is `map (NULL)` at 8.82 s; the slowest is the empty map at 13.17 s.
Four things move the write, and all four are measured:

1. **An empty map costs every row.** Three empty columns take 6.31 s for a
  million rows, while the EAV table only writes a property row for 24% of the
  events.
2. **NULL instead of an empty map is 33% faster** (13.17 → 8.82 s).
3. **One appender instead of two** — one write channel instead of two (on
  ClickHouse: 119 → 61 ms per batch).
4. **Six columns instead of three** is why the arrays are slower than the map
  (10.98 s against 8.82 s) and slower than the EAV's as well — each list carries
  its own offsets and validity.

**So the map wins the write, and it wins it twice.** Against the other map
shape it is 33% faster (13.17 s against 8.82 s), and against the EAV table it
is still faster (8.82 s against 9.43 s) — although the EAV row pays for two
appenders at once, which is point three above.

**The arrays are Plausible's shape** (`meta.key[]` + `meta.value[]`, and it runs in production),
and **on ClickHouse the arrays are 2.5× smaller than the map** (946,181 B
against 2,355,659 B). That is the one column the arrays win. **But a map
carrying ZSTD(3)** (the default codec of a map is LZ4) brings it to
**559,022 B**, so **with the right codec the map is 1.7× smaller than the
arrays on ClickHouse too**.

**And the arrays lose where it counts.** Our own API's two questions are
slower (a page of events 11.6 against 9.0 ms; a whole page read 12.7 against
8.4 ms), because they read six lists instead of three maps.

**The semantics differ too**, and that is a decision, not a detail:

|  | a missing key | the same key twice |
| --- | --- | --- |
| **EAV** | no row | the later one wins |
| **map** | NULL (**ClickHouse: 0**) | **an error** (one key, one value) |
| **arrays** | NULL (the position is not found) | **both are kept** |

**An empty map costs every row: three empty columns take 6.31 s for a million
rows; NULL is 33% faster (13.17 → 8.82 s) and `ZSTD(3)` brings ClickHouse's map to
559,022 B against the arrays' 946,181 B.**

## Why three types of map, and what it costs the SQL user

The maps are not one map of strings: **there are three**, one per value type
(`props_string` · `props_number` · `props_date`), so the value keeps its type.

**What that buys**:

- **a number is a number and a date is a date**, so a report can compare them
  without turning them into text first;
- **the type is in the schema**, so the dialect is the same on four engines
  (ClickHouse `Map(String, …)` · DuckDB `MAP(VARCHAR, …)` · PostgreSQL `JSONB` · SQLite `TEXT`).

**What it costs**:

- **the SQL user has to know the type.** `props_number['price'] > 100` and `props_string['plan'] = 'pro'` are different questions,
  and a filter that spans both has to say which one it means. **That is real
  friction, and we chose it.**
- **and it is a choice that belongs to a different period.** Plausible chose
  `varchar, varchar` — **every value is a string, the type is gone**. That is not a mistake,
  it is a different period: when we chose three maps, the main consumer of the
  data was an **AI agent** (which reads the shape, not a hand-written `WHERE`
  clause), and Plausible's choice was made when the consumer was a human writing
  SQL.

```sql
props_number['price'] > 100     -- a comparison of numbers
props_string['price'] > '100'   -- a comparison of text
```

**The reason that should decide it for you, if you write SQL by hand:** a
number stored as a number compares against a number. `props_number['price'] > 100` is a real comparison
— it excludes the rows where the price was `"100,00"` or `"100 USD"`, which a string
comparison cannot do at all. With one string map, `props_string['price'] > '100'` is a comparison of
*text*, and it will happily include `"9"` and `"1000"` in ways you did not mean. That
is the whole argument for keeping the types, and it applies whether the query
is written by a person or by an agent. **The agent is one reason; the type
comparison is the reason that survives when the reader is you.**

**The friction is one line of SQL per type — `props_number['price'] > 100` and `props_string['plan'] = 'pro'` are different
questions — and the payoff is that a number stays a number.** We keep the
types, so the SQL user has to know them, because the main consumer is an
agent. **Their trade is the values**: they are strings, so the SQL user does
not have to know — and the agent gets the strings.

**And the engines do not agree about a missing key.** ClickHouse returns
**0**, not NULL, and that has one consequence to state precisely: **a row
with a missing key is correctly excluded by a numeric comparison** — it
comes back as `0`, and `0 > 100` is false — **but it goes wrong under `= 0`, under
`IS NULL`, and under any existence check.** So on ClickHouse a filter has to say
`mapContains(props_number, 'price')` first (there is a test that checks this, so it cannot rot silently):

```sql
mapContains(props_number, 'price')
```

**Why only ClickHouse:** its `Map` columns have a fixed value type per column,
and a map has to return *something* of that type when the key is not there. A
number column has no "nothing" to return, so it returns the type's zero — `0`,
or `''` for a string map. The other three have a way to say "absent": DuckDB's
`MAP` and SQLite's `TEXT` return NULL, and PostgreSQL's `JSONB` returns JSON `null`.
ClickHouse's map lookup API does not have that option.

And PostgreSQL's `JSONB` **drops the type** and its GIN index only helps
containment, **not comparisons of values** — that is PostgreSQL's price, and
it is the price of the one backend that stores the properties as a single JSON
document rather than as three typed columns.

**`props_number['price'] > 100` is a comparison of numbers and excludes `"100,00"`; `props_string['price'] > '100'` compares text and
includes `"9"`.**

## One integer answers two questions, and the range of values is 0–3

**If you have no second layer yet, skip this section.** It is about a column
that says **whether a row has properties**, and a second column that is
**always 0 for now**. Both of them exist to make a *derived* view fast — and
if you have no derived views, neither of them earns its keep.

The fact table's column is an integer, and it says **which level**: **0
none · 1 event · 2 session · 3 visit**. The second column, `props_mask`, is **the
site's own acceleration bits** — one bit per property that a derived view
wants to be fast on.

**Why one integer instead of a boolean plus an integer** (7.34M rows, 5%
with properties, the properties scattered):

| layout | the hot tier | the cold tier | "has properties" | "the session-level rows" |
| --- | --- | --- | --- | --- |
| boolean + int | 3,158,016 B | 760,546 B | 1.61 ms | 1.09 ms |
| **0-3 int + int** | **2,633,728 B** | **531,012 B** | **1.20 ms** | **1.03 ms** |
| packed into one int (the level in the low bits, the flag in the high bits) | 2,633,728 B | 518,930 B | 1.15 ms | 1.42 ms (level filter) |

The middle row is the winner on both sizes and both filters. **One integer
answers two questions** — "has properties" is `> 0`, "which level" is `= 2` — and
**that one filter is 25.5% faster** (1.61 ms against 1.20 ms), and the two
together are 17% faster (2.70 ms against 2.23 ms) when the properties are
scattered. (When they are clustered, the two are equal.) The price: `has_props` is no
longer a boolean, and the docs have to fix the 0-3 range of values.

**And one mechanism that decided the layout**: the dimension being filtered
must be **its own column, with a small range of values**. Pack it into
another column's bits and the filter degrades into a **bit test**, which the
row groups cannot skip: `(x & 3) = 2` took 1.42 ms against `x = 2`'s 1.03 ms — **38%
slower**.

**Two different comparisons, and they are not the same number.** The 25.5%
is **one filter against two filters**, in the same layout — a filter you can
express against one column. The 38% is **the same filter written two ways**,
`x = 2` against `(x & 3) = 2`, in the packed layout. One is about how many questions you
ask; the other is about how the column is laid out.

**And why `props_mask` is added now, while it is still empty**: a column added later
is **NULL** on the old shards, and `NULL & 8` is NULL, not 0, so **the
acceleration's bit test would silently drop the historical rows**. So it is
added now, not when it has something to say. **That reason applies to you
only if you already have a second layer** — one derived view, or an aggregate
you rebuild — because that is what the bits are for. A single-file site with
no derived views has nothing to accelerate.

**And a note on the range of values**: it stopped at {0, 1} for a while —
boolean wins on the disk (0.109 against 0.216 B/row in the hot tier) and the
integer only wins on the filter (1.10 against 1.50 ms, at the edge of the
noise). So **the criterion is not "how many values can it take", it is "will
it grow"**, and the migration is lossless (TRUE → 1, FALSE → 0), so the type
can change whenever.

**`(x & 3) = 2` took 1.42 ms against `x = 2`'s 1.03 ms — 38% slower — so the filterable
dimension needs its own column, and `props_mask` must exist before the bits do (`NULL & 8` is
NULL).**

## Four things to take away

1. **The EAV table wins every read question and loses on everything else** — it
  is not the storage layer; it is **a view to derive later**.
2. **Three maps match six arrays on the disk and beat them on the write** — the
  same on the disk, faster to write, faster for a full-page read — and on
  ClickHouse they win **1.7×** once the codec is right. **The arrays are
  Plausible's shape**, which is why we measured them rather than guessing.
3. **The types are worth their friction** — a report should not have to turn a
  number into text to compare it, and `'9' > '100'` is a comparison of text, not of
  numbers. **Plausible chose strings, in a different period, for a different
  consumer.**
4. **A flag that will be filtered on must be its own column with a small range
  of values**, and the column that will hold bits **must exist before the bits
  do** — otherwise `NULL & 8` quietly loses your history. **Both of those only pay
  off once you have a second layer to accelerate.**

**Inline the properties: 13,880,845 B → 375,063 B (−97.3%), one write request
instead of two, and a property filter 0.6 → 6.5 ms.**

## What these numbers do and do not cover

1,000,000 events and 690,000 property rows for the three-way comparison (the
read table, the disk table and the write table are all from that one round);
7,340,000 rows for the flag layouts. Our DuckDB 2.0, a 128 MB limit, two
threads, the median of 3×5 runs. **A single run is not a number** — and we
once called "25% slower" a conclusion that turned out to be 6% when we
re-measured.

**A negative result we kept**: naming the column in the SQL does *not* prune
on either side — the narrower the filter, the flatter the time (EAV
29/31/31/30 ms, map 34/35/34/31 ms, across 10% / 1% / 0.1% / no filter), so
**EAV's filter is faster — 29/31/31/30 ms against the map's 34/35/34/31 ms —
because it reads two columns of a narrow table, not because of pruning.**

The method is written out in this article; the raw output is in the [`benchmarks`](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) folder
of the public repository. Take this one: every number here comes from one
measured round on DuckDB 2.0 with a 128 MB limit, and the raw output is in the
repository —

## Start now: check which shape you have

Three checks, and each one has a command behind it.

**How to check: one query. Why it matters, in one line: the shape decides
what your disk costs.** Run it now: the two commands against your own
instance, then a look at your own table structure, and then decide whether
your properties table is one you will query or one you will not.

### 1 · Which shape is your properties table in?

**The check:** look at your schema. If there is a table whose rows are
*properties* rather than *events* — one row per property, with a key column
and a value column — you have the EAV shape, and every read of an event has to
join to it. If the properties are columns on the event row — a map column, or
a key array and a value array — you are on one of the two inline shapes.

**Why it matters, in one sentence:** the EAV shape is the fastest to read
and the biggest to store, and the inline shapes are the opposite. Whichever
you pick, the properties table is either a table you query or a table you
stopped querying.

### 2 · What shape are your properties in, and how many types do you need?

**The check:** one property, one value. Look at it:

- **a number** (`19.99`) — it belongs in a typed column, because then `> 20` is a
  comparison of numbers.
- **a date** (`2026-11-26`) — a date column, so a range filter compares dates.
- **Everything else** (`pro`, `/pricing`) — a string column.

**How many types you need is the number of kinds of value your properties
actually have** — not the number of properties. One property that is
sometimes a number and sometimes a string is two kinds; decide which one wins,
and keep the other as text.

### 3 · How much of your disk is the properties?

**The check:** for a DuckDB install, look at the database file and at the
data directory:

```bash
ls -lh                              # the database file
du -sh sumimi/data.duckdb.sites/    # the data directory: one file per site
```

**Note that the events are not in that file** — the main file holds only the
site list and the bookkeeping, and each site has its own file in `sumimi/data.duckdb.sites/` (named
`s_<id>_<hash>.duckdb`), so pick the site's file and read the columns inside it. Then look at one
column's cost:

- **our shape** — the three property columns are `props_string`, `props_number` and `props_date` on the event
  row. `approx_count_distinct(props_string['plan'])` tells you how many distinct values a property takes, and `sum(map_keys(props_string))` tells
  you how many entries the column holds in total — the two numbers you need to
  size it.
- **the EAV shape** — the properties are their own table; the row count is the
  number of properties you have, and each one carries a key and a value in
  separate columns.

**And the decision to make:** if you are on the EAV shape and the disk is
not your constraint, **leave it alone** — it is the fastest shape to read,
and that is a real asset. Move the properties inline when one of these becomes
true: the disk is tight; the join's memory is the thing that blows up your
queries; or you need to write the same event row more than once. [The CLI reference](/cli/) has the
commands; `sumimi events` shows the raw rows, and `sumimi config` prints the whole resolved
configuration — the schema, the backend and the retention window are all in
that one dump:

```bash
sumimi events
sumimi config
```

**`sumimi events` shows the raw rows and `sumimi config` prints the resolved schema; if the
properties are inline there is nothing to move.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.