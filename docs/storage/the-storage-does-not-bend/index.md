---
title: The storage does not bend to the analysis demands
description: Analysis demands diverge: nobody can enumerate them, and nobody can guess them. So the storage must not bend to them — an index serves them instead.
og_description: Analysis demands diverge: nobody can enumerate them, and nobody can guess them. So the storage must not bend to them — an index serves them instead.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: The storage is not designed for any one analysis, because **the analysis demands diverge**. What serves them is an index — it sits beside the data and changes nothing about how the data is stored.
heading: The storage does not bend to the analysis demands
nav: The storage does not bend
article: post-body
---

## The principle

Every product that stores events eventually gets asked for a report nobody
planned. The demands **diverge**: nobody can enumerate them, and nobody can
guess them.

So **the storage must not bend to them**. Designing the shape around one
particular analysis freezes that query into the data, and the next one still
has nowhere to go.

What does not freeze anything is **an index**: it sits beside the data, it
can be added later, and it changes nothing about how the data is stored. So
the demands are served with indexes, and the storage stays what it is.

## The words on this page

**A property** is a custom key and value you attach to an event — the plan a
visitor is on, the price of the thing they looked at, where they came from.
**A map** is a column that holds key-value pairs inside one field, rather
than a column per key.

## The number

Two ways to hold the same properties, measured on the same rows. The second
column is the size on the disk; the third is the time a report that filters by
a property value takes. Read the two rows together: the shape that is cheap on
the disk is the one that is slow to query.

| The properties | On the disk | A report filtering by a property |
| --- | --- | --- |
| in their own table, one row per property | 13,880,845 B | 0.6 ms |
| in three map columns in the fact table | **375,063 B** (−97.3%) | 6.5 ms |

The same batch of properties: **97.3% smaller on the disk**, and **about
ten times slower to query by property value** — 0.6 ms against 6.5 ms. These
two numbers point in opposite directions — one of them saves space, the other
one costs queries. That is the trade in one table: the shape that fits every
future question is the one that pays on every query that touches one property.

## How big that is, in absolute terms

The table was measured on **1,000,000 events carrying 690,000 property
rows**, on DuckDB 2.0 with a 128 MB limit and two threads, taking the median
of fifteen runs. So these are not small numbers about a small dataset:

- **13,880,845 B** is about **13.2 MB** — the property table for a million
  events, one row per property.
- **375,063 B** is about **366 KB** — the same properties as three map
  columns inside the event rows themselves.
- The difference is about **12.9 MB per million events**, which is what you
  get back on the disk for every million events you keep.

And the two timings are the same kind of number as the panel queries on the
[home page](../../): **0.6 ms and 6.5 ms are both far below what a person notices**. A
person cannot feel 6.5 ms; they start feeling it somewhere around 100 ms,
which is where a request that has to travel to a server and back usually
lands. So the honest reading of the table is: **on a site small enough that a
million events is months of traffic, the ten times is a trade you will never
feel**, and you should take the 97.3%.

On a site large enough that a million events is a week, the property filter
starts to matter — and then the answer is not to change the shape but to add
an index on it, which is the rule this page is about.

## Where it lands in the product

A fixed shape cannot answer every question. Our `has_props` column and the three typed
property maps are the compromise: a report that filters by a property value
reads the map column of the fact table (6.5 ms) instead of the two columns of
that narrow table (0.6 ms). **The loss is on the record**.

`has_props` is a single integer column on the event row — and it is a **level**, not
a flag. **0** means the row carries no properties at all; **1** means the
properties are the event's; **2** means they are the session's; **3**
means they are the visit's. The name is still true — a row has properties
exactly when the value is not zero — but the level is only known after that.
It lets a report skip the rows that carry none, and the property reports are
built on it.

Beside it sits `props_mask`: **the site's own acceleration bits**, and it is **0 on
every row today**. It is there from the start because a column added later is
NULL in the shards that are already written — and `NULL & 8` is NULL, not 0, so the
bit test would drop the old rows from the answer.

**The second layer** is what this trade is meant to be paid back on. It is
not in the product today. It is the plan for a **wide table as the base** —
one column per property value that is actually queried — with **light
aggregate views** on top of it, so the reports that need to be fast read the
narrow table and everything else reads the event rows. When it exists, you
will be able to turn it on; until then, **you do not need to know about
it**, and the shape you have is the right one for a site of your size.

The same rule is why the columns keep their types. A number is a number and a
date is a date, so a report can compare them without turning them into text
first — and an index on a typed column is a real index.

## What this means for you

**Which case you are in**: a site whose whole traffic is under a million
events is in the first case, and the property filter costs you nothing you can
feel. Past that, the property filters are the ones that get slow.

- **To look:** the properties your site sends are the custom keys you attach
  to an event in your own tracker code — and `sumimi events --db <path> <site>` shows the raw records with
  them.
- **To check the size:** the file on disk is the whole story — `PRAGMA database_size` in any
  DuckDB client, or `ls -l` on the site file. The three property columns are the
  97.3% that the event rows otherwise pay.
- **To decide:** do not change the shape of your data for a report you want.
  Add an index, or use the reports the `sumimi` CLI already has, and let the storage
  stay as it is. If your site only ever uses one or two property keys, you are
  already paying the smallest possible price — the three map columns are three
  columns whether you fill one of them or all three, and the empty ones cost
  almost nothing.

## Where the full experiment is

The four stories behind the choice, with the numbers that made it, are in [Inlining your event properties shrinks their storage by 97% — the EAV table still wins every read](../../blog/where-the-properties-live/).
This page states the rule and the trade; the experiment there shows how each
shape was measured.

Six principles. The previous one is [order is the lever on compression](../order-is-the-lever/); the next one is [the shape is written once](../the-shape-is-written-once/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
