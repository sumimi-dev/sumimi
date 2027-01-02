---
title: The unit of a timestamp is the lever
description: DuckDB bit-packs timestamps and a segment's width is the range inside it — so the unit decides the size, and truncating the values saves nothing.
og_description: DuckDB bit-packs timestamps and a segment's width is the range inside it — so the unit decides the size, and truncating the values saves nothing.
og_type: article
json_type: BlogPosting
json_name: Sumimi 数咪咪
section: Blog
date: 2026-12-05
date_label: 5 December 2026
read: 4 min read
lede: Truncating a timestamp to milliseconds saves **not one byte**. Changing its **unit** to milliseconds saves a third of the column. The difference is what bit-packing measures.
heading: The unit of a timestamp is the lever
nav: The unit of a timestamp is the lever
article: post-body
---

## The principle

DuckDB's timestamps are **bit-packed** — stored as bits, using only as many
bits as the values need — and the width of a **segment** is **the range
inside it**. A segment is the block of rows the engine compresses at once: a
few thousand values of one column, packed together.

The range is the span from the smallest value in the segment to the largest.
The **jitter** is how much neighbouring values wobble up and down. They are
different things, and only the first one decides the width. A concrete pair:
the values 1 700 000 000 000 and 1 710 000 000 000 (milliseconds) have a range
of ten billion, so the engine needs about 34 bits to hold them; the same two
values as microseconds have a range of ten trillion and need about 44.
Meanwhile two neighbouring values that differ by one millisecond but sit
either side of a large base — jitter without range — cost the same as the
range says and no more.

So truncating the values buys nothing: a value that is already
millisecond-precise does not narrow the range. **Changing the unit** does:
microseconds to milliseconds is a thousand-fold smaller interval, and it takes
ten whole bits off the width.

## The number

Two timestamp columns, measured in five shapes: `created_at` in three and `session_start` in two.
The third column is the bytes a row costs; the fourth is the width of one
packed segment in bits. The first and third rows are the point of the whole
page: they differ in the truncation, not in the unit.

The two columns are `created_at` — the time the event happened — and `session_start` — the time the
session began.

| The column | The shape | Bytes a row | The bits |
| --- | --- | --- | --- |
| `created_at` | `TIMESTAMP` (microseconds) | 3.98 | 31.8 |
| `created_at` | **`TIMESTAMP_MS`** | **2.65** | **21.2** |
| `created_at` | `TIMESTAMP`, values truncated to ms | 3.98 | 31.8 |
| `session_start` | `TIMESTAMP` (microseconds) | 4.74 | 37.9 |
| `session_start` | **`TIMESTAMP_MS`** | **3.13** | **25.0** |

The first and third rows are the same measurement twice: the same column, the
same values, truncated or not — and they come out identical, 3.98 bytes and
31.8 bits either way. The bits are what one packed segment costs, and the
bytes are what that segment costs on the disk. **10.6 fewer bits is about
0.17 fewer bytes** — **10.6 bits ÷ 64 bits a word ≈ 0.166 bytes**; the 1.33
bytes actually saved is more than that, because the packed segment boundaries
line up with the words. That is why `created_at` goes from 31.8 bits to 21.2, and from
3.98 bytes to 2.65.

On the whole instance that is **−9.2% on the disk**, with the query times
unchanged.

## Where it lands in the product

Both timestamp columns are stored in milliseconds, and that is a promise about
the shape: a report can group by the second or the minute without the storage
having to keep a precision nobody asked for. If your own timestamps are
microseconds and you have promised millisecond resolution, `TIMESTAMP_MS` is the shape
that fits that promise — **seconds are smaller still, but they throw the
milliseconds away**.

## What this means for you

This is the one of the six that you can apply to your own data in an
afternoon, and it needs no migration: it is a decision about the type you
write.

- **To look:** the type of your own timestamp column. In DuckDB, `DESCRIBE my_table` prints
  the type of every column; `TIMESTAMP` means microseconds, `TIMESTAMP_MS` means milliseconds.
- **To check the cost:** the bytes a column costs are visible in the file —
  `PRAGMA storage_info('my_table')` gives the compressed size of each column, and `PRAGMA database_size` gives the whole file.
- **To decide:** pick the unit that matches the precision you promised.
  Seconds if you report by the minute, milliseconds if you report by the second,
  microseconds only if you truly need them. And do not bother truncating values
  inside a microsecond column — it saves nothing at all, as the third row of the
  table shows.

## Where the full experiment is

The whole table, including the methods the engine refuses to write, is in [DuckDB's own compression beat every method you can name on all 51 columns — the only lever left is your timestamp unit, worth 9.2% of the instance](../../blog/duckdb-compression/).
This page states the rule about the unit and the number behind it; the
experiment there shows the method and the per-column comparison.

Six principles. The previous one is [the storage problem can be solved by Parquet-ifying it](../parquet-ifies-the-storage/); the next one is [order is the lever on compression](../order-is-the-lever/).

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
