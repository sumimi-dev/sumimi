---
title: Your Postgres disk fills up and never gives the space back — the same disk now holds seventy-two years of history
description: Your Postgres disk fills up and never gives the space back, and every panel opens with a stutter — one storage engine fixes both. The same 20 GB disk now holds seventy-two years of history.
date: 2026-11-05
date_label: 5 November 2026
read: 7 min read
lede: **Your Postgres disk fills up and never gives the space back, and every
                panel opens with a stutter — they are one problem, and one storage engine fixes
                both.** I hit both on a 1 GB VPS with a 20 GB disk running Umami for a
                few small sites, then moved to DuckDB compiled into a single binary: the same
                disk now holds seventy-two years of history where 1.25 years used to fit. Below
                are the measurements, the three queries that tell you where your own site
                sits, and the two cron jobs that keep it that way.
---

- **Who is affected:** self-hosters running Umami — or any PostgreSQL-backed
  analytics — on one small box, where the disk only ever grows and every panel
  aggregates months of rows on each click.
- **Who is not affected:** you, if your disk is fine and your panels open fast;
  and nobody has to touch their frontend or their tracking script — the Umami v2
  HTTP API is implemented, so the official dashboard and the official tracker
  work against it unchanged.
- **Where it stands:** Sumimi is open source and the migration command exists
  (`sumimi migrate umami --pg <url>`); every number below was measured on one 1 GB / 1 core / 20 GB box whose
  PostgreSQL had grown to 12.96 GB, **83% of it indexes**.

This post is about **Sumimi** — the tool I built — and why I moved off Umami
and PostgreSQL to get it: what I did about it, what it cost, and why the two
symptoms turned out to be one problem rather than two. The fact that decided
it for me is that **Sumimi implements the Umami v2 HTTP API**. The official
Umami dashboard and the official Umami tracker both work against it unchanged
— I kept my frontend and my tracking snippet and replaced only what was behind
them. There is no rewrite, and there is a migration command for the data I
already had (`sumimi migrate umami --pg <url>` — the old database's URL is required). Everything below is
about what the storage engine does to the same workload.

## The box, and what it takes to run Umami on it

The setup was a small VPS: **1 GB of RAM, one core, a 20 GB disk**, running
[Umami](https://umami.is) for the traffic statistics of several small sites — a personal blog, a
static site, a couple of side projects. It is not a big machine and it was
never meant to be one. It was the box I already paid for, and the sites were
small.

Umami is good software, and that is worth saying plainly. What follows is not
an argument against it — it is about what a *different storage engine* does to
the same workload.

**What it takes to install, so the comparison is fair:** Umami wants
**PostgreSQL and Redis** — a database server, a cache, and the queue between
them, each one something to install, secure, back up and upgrade. What I
wanted was **one binary and one directory**: no database server, no cache, no
queue, no object store, no container orchestration. Copy one file to the box,
run one systemd unit.

**So this is not good software against bad software: it is one binary and one
directory against a database server, a cache and a queue.**

## Symptom one: the disk fills up, and 83% of it is indexes

The disk kept filling up. Not slowly, and not at a rate I could plan around:
every few months I noticed the box was unhappy, looked at what had grown, and
pruned by hand. Umami stores every page view in PostgreSQL — one row per view,
in a table with about thirty columns — and on top of that it maintains
**thirty indexes**. Measured on that database: **83% of the space was
indexes** — 10.78 GB of the 12.96 GB it takes.

And here is what made it impossible to plan around: analytics data is
**append-only**. Almost everything that arrives is new. Almost nothing is ever
updated or deleted. PostgreSQL does not hand space back to the filesystem — it
needs `VACUUM FULL` — and Umami has no automatic retention window. So the file only ever
grows, and the only question was when I would notice.

**The disk did not fill up because there was too much data; it filled up
because 83% of it was indexes, and nothing ever handed the space back.**

## Symptom two: every panel opens with a stutter

The second symptom is the dashboard. Every time I opened a panel there was a
stutter — a beat of delay before the numbers appear. After six months of
history, the stutter had become a wait: the page was aggregating half a year
of rows on every click, over a network connection to a database that was
itself busy.

The two symptoms look unrelated. They are the same problem seen from two
sides: a storage model that is a bad fit for data that only ever grows.

**Both symptoms are one problem — a storage model that does not fit data that
only ever grows.**

## Why a row store is the wrong shape for data that only grows

Two sentences, because you do not need the mechanism to make the decision. A
row store keeps a whole record together because records get read whole — and
analytics records do not get read whole: a panel reads *one column* across
millions of rows and ignores the rest. And it carries a cost per row — a
header, a null bitmap, alignment — plus **thirty indexes**, where a column
store needs none of them.

**Where the waste actually is:** not evenly spread, but in three places. The
**indexes** are two thirds of the space. The **session attributes** — the
referrer, the browser, the screen, the country — are kept in a **separate
key-value table**, one row per attribute per session, which is a table of
mostly-repeated short strings. And the **URL and the title** are stored in
full on every row, so the same page path is written out again and again. Those
are the three places the space goes; the mechanism behind it is in [why a columnar engine](/blog/why-duckdb/).

So my question stopped being "which analytics tool should I use" and became
"which storage engine". If the same 20 GB disk could hold **seventy-two years
of history instead of 1.25 years**, then the pruning chore would disappear —
and something else would appear in its place: a history long enough to be
worth reading.

> **What the number actually is**
>
> **One line: my PostgreSQL disk ÷ 50 is roughly what the same history weighs
> after the move.**
>
> **On a 20 GB disk running a few small sites, the 1.25 years of history that
> used to fill it now take seventy-two years** — 1.25 years times the 57.5× the
> whole database takes. The factor moves with how repetitive my URLs and titles
> are: **50×** at the conservative end, 85× at the other, and the sites in
> question sit at the conservative end. The point is not the multiplier; the
> point is that the disk stopped being the thing I think about.
>
> **Where the range comes from:** the 85× is the marginal cost of one more row
> with the fixed overhead removed; the 50× still carries some of it. The other
> thing that moves the number is how repetitive my data was — 36.8 bytes a view
> on synthetic data with 5 000 URLs, 81.4 on realistic data with 50 000 long
> URLs, and 204.6 in the worst case where every value is unique. **It is the URL
> and the title that decide which end I am at.** The section below tells you how
> to find out roughly where your own site sits.
>
> **These are three calibers, and none of them substitutes for another.** "1.25
> years became seventy-two years" is **the space factor applied to one disk** —
> how much history that disk holds; the 28× on the home page is the **whole
> database** against Umami; and the 50–85× here is the **marginal** cost of a
> row. Read each against the thing it measures.

Read that callout as three separate measurements, not as one:

| The number | What it measures | Where it comes from |
| --- | --- | --- |
| **1.25 years → seventy-two years** | The space factor applied to one disk — how much history that disk holds | 1.25 years × the 57.5× the whole database takes |
| **28×** | The whole database against Umami | the 28× on the home page |
| **50× – 85×** | The marginal cost of a row | 85× is one more row with the fixed overhead removed; 50× still carries some of it |

The second thing that moves the number is how repetitive your data is — that
is the row cost per page view:

| Your data | Bytes a page view |
| --- | --- |
| Synthetic data with 5 000 URLs | **36.8 B** |
| Realistic data with 50 000 long URLs | **81.4 B** |
| Worst case — every value unique | **204.6 B** |

**The waste is not spread evenly: the indexes are two thirds of it, the
session attributes are a table of repeated short strings, and the URL and the
title are written out again on every row.**

## How to judge for yourself how much you would save — three queries

A rough method, in three steps, using what you already have. It will not give
you the 50× to two decimal places; it will tell you whether you are at the
conservative end or the aggressive one, and it will tell you the number you
care about: what your disk would look like afterwards.

1. **Find out how much of your PostgreSQL space is indexes.** That is the part
  that goes away entirely, and it is the same two thirds on every installation:

  ```bash
  psql -c "SELECT relname,
         pg_size_pretty(pg_total_relation_size(relid)) AS total,
         pg_size_pretty(pg_indexes_size(relid)) AS indexes
  FROM pg_stat_user_tables
  ORDER BY pg_total_relation_size(relid) DESC;"
  ```

  **Two thirds of that total is the part a column store does not need.** Write
  the total down — that is the number the second step divides.
2. **Count your views and your pages.** The saving depends on how repetitive your
  URLs and titles are:

  ```bash
  psql -c "SELECT count(*) AS events FROM website_event;"
  psql -c "SELECT count(DISTINCT url_path) AS distinct_urls FROM website_event;"
  ```

  **If the number of distinct URLs is a small fraction of the views, you are at
  the conservative end** — the same URLs written out over and over compress
  well. If almost every view has its own URL (query strings, unique
  identifiers), you are at the aggressive end and the saving is smaller.
3. **Do the arithmetic, roughly.** Take the total from step one and divide it by
  **50** — that gives a rough estimate of what the same history weighs after the
  move. Then, if your URLs are mostly unique (step two), use **85** instead of
  50; if they repeat a lot, stay at 50. **This is a rough estimate: two
  different calibers are being mixed** — the total on your disk divided by a
  marginal-cost ratio — so the error can be a factor of several either way.

  **Concretely: if your PostgreSQL is 14 GB and you have six months of history,
  the same history lands somewhere between 170 MB and 280 MB** — and a 20 GB
  disk that held 1.25 years now holds seventy-two years. The point is not the
  exact figure; the point is that the pruning chore disappears and the disk
  stops being a thing you think about.

And if you would rather not do the arithmetic at all: **migrate a copy and
look.** The `sumimi migrate umami --pg <url>` command reads your existing database without changing it, and
[what a migrated database weighs](/blog/after-the-migration/) has the measurements.

**Three queries are enough to know whether your own disk is at the
conservative end or the aggressive one — and the answer is a number you can
act on, not an opinion.**

## What changes when the engine changes: DuckDB, compiled into the binary

**DuckDB**: a columnar engine that is compiled into the binary. That last part
is what makes it fit the box. There is no database server to install, secure,
back up, upgrade or run out of memory — the whole engine is a file on disk,
and the file is the database.

This choice also opened up a few things that are not about the storage engine
itself but came out of it:

- **One binary, one directory.** The release archive holds an executable and a
  directory. There is no queue to operate, no cache to tune, no object storage,
  no container orchestration. Copy one file to the box, run one systemd unit,
  and it is done.
- **The panels became fast.** The same queries that took a quarter of a second
  now take milliseconds, because the engine reads the column it needs and
  nothing else. **Be fair about how much of that is the engine and how much is
  the data volume**: the stutter was mostly *aggregating half a year of rows*,
  so the bigger half of the win is that I now have a fortnight of rows to
  aggregate instead of six months — the engine change is the rest.
- **The history became worth keeping.** With a retention window and a rolling
  deletion policy (`sumimi prune`), old data leaves on its own and the data never grows
  without bound.
- **Backups became trivial.** An instance is one directory, so a backup is one
  directory copy; a nightly cron job and an off-box copy are the whole
  disaster-recovery story.

**Switching the engine is what turns "one database to install" into "one file
to copy" — and it is what makes the panels fast enough to keep every row.**

## Where the two symptoms stand now: a status monitor, not a chore

The tool stopped being a chore and started being a **status monitor**. The
last step is the one that is easy to miss: once the history is cheap enough to
keep for years, the analytics stop being a report I look at when something
feels wrong and start being a signal I can compare against. Did that deploy
actually help? Is the traffic shape healthy? Did that outage show up? A
dashboard with six months of history answers those; a dashboard with a
fortnight of history does not.

So, the two symptoms this post opened with:

- **The disk.** It stopped being the thing I think about. Seventy-two years of
  history now fit where 1.25 years used to, and the pruning chore went away with
  them.
- **The stutter.** It is gone, for two reasons at once: the panels read a column
  instead of aggregating a row store, and there is a fraction as much history
  left to aggregate.

**When the data only ever grows, the storage model is the thing to choose —
not the tool. Both symptoms here were one problem.**

## Three things to do after you switch

The checklist, in the order that saves you the most surprises.

1. **Move your existing history across.** You are not starting from zero: `sumimi migrate umami --pg <url>`
  reads the old PostgreSQL database and writes it into ours, and [what a migrated database weighs](/blog/after-the-migration/) has the
  measurements. Do this *before* you turn anything off, and keep the old
  database until the new one has been running for a few days.
2. **Set the retention window.** This is the setting you will think about every
  week, so it is worth setting explicitly rather than leaving the default. `SUMIMI_RETENTION_DAYS`
  in the environment file sets it for new sites (`0` means keep forever); each
  site can override it with its own `retentionDays`. Then `sumimi prune` enforces it — old data leaves
  on its own. **Without a cron job and without pruning, the history still only
  grows**, and you have traded one slow disk for another.
3. **Change the cron.** Two jobs, and this is the whole backup story:

  ```bash
  # prune: enforce the retention window
  # stop the service first — the CLI must not open a file the server has open
  15 3 * * *  sumimi service stop --dir /var/lib/sumimi && \
               sumimi prune --db /var/lib/sumimi/data.duckdb && \
               sumimi service start --dir /var/lib/sumimi

  # backup: stop the service, copy the instance directory, start it again
  30 3 * * *  /usr/local/bin/sumimi-backup
  ```

  An instance is one directory, so the backup is a copy of it — and a copy on
  the same box is not a backup. **Stop the service before you copy**: DuckDB's
  write-ahead log means a live copy can otherwise come out incomplete, and the
  same is true of `prune` — it works on the file directly, never on a file the
  server has open. The [self-host guide](/self-host/) has the whole script, and it is about ten lines. Keep
  one copy off the box, and keep the old database for as long as you want the
  old history.

And the one thing you do *not* have to do: **change your frontend or your
tracking script**. The Umami v2 HTTP API is implemented, so the official
dashboard and the official tracker work against it unchanged.

**Three things, in this order: migrate the history, set the retention window,
put the two cron jobs in — skip the last one and you have only traded one slow
disk for another.**

## What you can check yourself before you decide

Three things, before you decide.

1. **How much of your PostgreSQL is indexes** — the two queries in the section
  above. It is the part that disappears entirely, and it is the single biggest
  line in the bill.
2. **How repetitive your URLs are** — the second query. It decides whether you
  land at the 50× end or the 85× end of the range.
3. **What your current disk actually holds**:

  ```bash
  du -sh /var/lib/postgresql/
  df -h /
  ```

  That is the number you divide by 50 (or by 85 if your URLs are mostly unique)
  to get a rough estimate of the weight after the move. And if the answer is "my
  disk is fine, actually", then the case for switching is the other symptom: the
  panel that stops when you click it.

The measurement behind the number is in [why a columnar engine](/blog/why-duckdb/); how much traffic the box can
actually take is in [how much traffic a 512 MB / 1 vCPU server can take](/blog/how-much-traffic/). Or go straight to the [documentation](/docs/), if you would rather just
install it.

**These three checks cost nothing and they tell you whether the switch is
worth it on your box — before you install anything.**

## Start now: migrate a copy and look at the size

If you would rather have the number for your own data than an estimate, the
fastest way to get it is to move a copy and weigh it:

```bash
sumimi migrate umami --pg <url>
```

It reads the old database without changing it, and [what a migrated database weighs](/blog/after-the-migration/) has the measurements.
Do it before you turn anything off, and keep the old database until the new
one has been running for a few days.

**Start now: run that one command against a copy of your database and compare
the two sizes — it changes nothing in your old database.**

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.
