---
title: Six principles for storing web-analytics data
description: Six rules for storing website analytics on a small disk, each with a measurement: row order, indexes, one shared schema, append-only data, Parquet, the unit.
og_description: Six rules for storing website analytics on a small disk, each one with the measurement behind it: row order, indexes versus shape, one shared schema, append-only data, Parquet history, and the unit of a timestamp.
og_type: website
json_type: Blog
json_name: The Sumimi blog
section: Blog
date: 
lede: A website analytics product stores data that only ever grows. That one fact decides most
          of what follows: how the rows are ordered, what gets an index, what shape the schema has,
          where the history lives, and how a timestamp is written down. These are the six rules we
          work by, and each one has a number behind it.
heading: Six principles for storing web-analytics data
article: none
---

## The six principles

Each page states the rule, says why it is true, and gives the measurement. The
six can be read in order — each one follows from the one before it.

**What these six are, and what they are not.** They are **the product's
rules** — the decisions we made about how Sumimi stores data, each one backed
by a measurement. They are **not** a configuration guide: none of them asks
you to change your Sumimi instance — two of them are about data you write
yourself. What they give you is the reasoning, so that when you look at your
own data you know which question to ask. Where a rule *is* something you can
apply to your own data, each page says so at the end, under **What this means
for you**.

Three of the six are about parts of the product you will never touch — the
shape shared by four engines, the tiering, the internal write path. Two more,
the order of the rows and the unit of a timestamp, are about data you write
yourself — the sort key and the unit are yours to pick. Read the summaries:
each one ends with what it means for the person running the thing.

::: post-list

::: card list h3 | [Order is the lever on compression](/storage/order-is-the-lever/)
A column store compresses by looking at what sits next to what, so the order
you write your rows in is part of the data's shape. On the same rows a
different key was worth **8.5%** of a Parquet shard — and only 1.6% of a
DuckDB file, because its dictionaries and bit-packing do not reward adjacency.
**As a user:** if your history is in Parquet, the sort key is the first
thing to try; if it is in a DuckDB file, it is worth 1.6% and you should leave
it alone.
:::

::: card list h3 | [The storage does not bend to the analysis demands](/storage/the-storage-does-not-bend/)
Nobody can enumerate the reports a product will be asked for. So the storage
keeps one fixed shape and the demands are served by indexes, which sit beside
the data and change nothing about how it is stored. The price of that choice:
the shape that is 97.3% smaller on disk filters about ten times slower. **As
a user:** do not change the shape of your data for a report you want — add an
index instead. And below a million events the ten times is smaller than you
can feel.
:::

::: card list h3 | [The shape is written once](/storage/the-shape-is-written-once/)
The same rows have to live in DuckDB, SQLite, PostgreSQL and ClickHouse, and
the reports must give the same answers on all four. That works because the
schema, the write path and the read path are written once, and each engine
contributes only one line: how that engine spells a column. Switching backend
is then a change of engine, not a rewrite. **As a user:** if you run the
default backend, this one is not for you — except for its last paragraph:
moving to another backend can keep the numbers and lose a query capability.
:::

::: card list h3 | [Append-only data is where the column store wins](/storage/append-only-is-the-dividend/)
A row store repeats a value every time it appears and carries a per-row
overhead; a column store compresses that repetition instead. The advantage
only exists for data that is never updated or deleted — which is exactly what
an event table is. Same rows, one round: 50.8 MB on DuckDB with the cold tier
on, 1,110.6 MB on PostgreSQL. **As a user:** the test is one question — does
your data ever get rewritten? If not, take the saving; if part of it does,
keep that part out of the event rows.
:::

::: card list h3 | [The storage problem can be solved by Parquet-ifying it](/storage/parquet-ifies-the-storage/)
A row store writes fast and reads slowly; a column store writes slowly and
reads fast. The hot tier only holds the last few days, so the two can be
combined: the recent days in a row store, the history in Parquet, and the
queries in the columnar engine over both. **As a user:** the cold tier is on
by default — your disk holds the traffic at the smaller size without you
asking for it — and you can open its shards yourself: they are ordinary
Parquet files.
:::

::: card list h3 | [The unit of a timestamp is the lever, not its precision](/storage/the-unit-is-the-lever/)
Truncating a timestamp to milliseconds saves not one byte. Changing its unit
to milliseconds takes ten whole bits off the packed width and saves a third of
the column — on the whole instance, 9.2% of the disk, with the query times
unchanged. **As a user:** this is the one you can act on today if you write
your own data. Pick the unit that matches the precision you promised, and stop
truncating values inside a microsecond column — it buys nothing.
:::

The measurements behind each rule are in the [blog](../blog/) — one experiment per rule,
with the method, the traps and the numbers that did not come out as expected.
The [six principles in one page](../blog/the-retrospective/) is the short version, if you would rather read the arguments in one
sitting.
