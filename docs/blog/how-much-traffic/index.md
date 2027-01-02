---
title: A 512 MB VPS does about 8 000 requests a second — set the gate to that
description: 20 000 requests a second on a 512 MB box — 182 MB of the promised 256 MB — and about 8 000 over a real network on one core.
nav: How much traffic
date: 2026-11-09
date_label: 9 November 2026
read: 9 min read
lede: **A 512 MB, 1 vCPU box takes about 8 000 requests a second over a real network,
                and the memory it needs for that is 182 MB of the 256 MB Sumimi promises.**
                That 182 MB was measured on a 2 vCPU Linux machine at 20 000 requests a second over
                the loopback, where
                the peak stops growing: 110 MB at 5 000, 115 MB at 10 000, 182 MB at 20 000 and
                182 MB at 40 000. The single-core ceiling is derived from that measurement — about
                10 000/s — and the network takes about a fifth of the memory, which is why 8 000/s is
                the number to run. Below: where each number comes from, what it is worth, and the two
                traps that made the first answer wrong.
---

- **Who is affected:** you, if Sumimi runs on a single-core box — 1 vCPU with
  512 MB or 1 GB of RAM — and you want to know how much traffic it takes and
  what to set. On that box the limit is the CPU and the network, not the memory.
- **Who is not affected:** an ordinary small site. A personal blog with 500
  visits a day asks for 0.006 requests a second, about a
  one-and-a-half-millionth of the ceiling; a multi-core box is bounded by its
  own core count instead, and reaches more than 40 000 requests a second.
- **Where it stands:** the memory numbers were measured on a 2 vCPU Linux
  machine; the single-core 8 000/s is derived from two measured ceilings, not
  measured directly; every table below states its own conditions at the top. The
  gate defaults to 20 000/s on the minimum tier, and **setting it to 8 000 on a
  single-core box is the one thing in this post worth doing yourself**.

**A request is one statistic report from the browser** — a beacon your page
fires at the analytics endpoint. The table near the end turns your own site's
daily traffic into the requests per second that number means.

**Two words first, because the tables below use them everywhere.** A
**tier** is the memory budget the server sizes itself to, and there are only
two: **minimum** (a 1 vCPU / 512 MB box, the process stays under 256 MB) and
**recommended** (a 1 vCPU / 1 GB box, under 512 MB). In plain terms: **a
box with 512 MB of RAM or less lands on the minimum tier, and a box with 1 GB
or less lands on the recommended tier**. The server picks the tier from the
memory it can see, so **if you have not set anything, you are on the tier
your box's RAM puts you on** — and you can override it. **On a 512 MB VPS
there is nothing to set**: whichever way you count it, that box belongs to
one tier or the other. The **gate** is the rate limit in front of the
collector: the server admits that many requests a second and refuses the rest
with a `503`.

## The question, in numbers you can use

Sumimi promises to stay inside **256 MB on a 512 MB box** and **512 MB on a
1 GB box**. A promise like that is only useful if you can turn it into a
number of visitors. So: how many requests a second can a one-core VPS take
before the promise breaks?

The answer has to be a measurement, because the memory a request costs is not
a property of the request. It is a property of the churn — how fast the
allocator is asked for memory, and how much of that memory it keeps.

**One core is about 10 000 requests a second and about 8 000/s over a real
network, and the memory for it is 182 MB of the 256 MB promised.**

## How the numbers were measured

The load generator and the probe live in a separate repository, [sumimi-gotest](https://github.com/sumimi-dev/sumimi-gotest). It is
written in Go with the standard library only, so it runs on a machine that has
nothing on it but the server. It is a **second implementation of the API on
purpose**: a probe that shares code with the server cannot disagree with it,
and a probe that cannot disagree cannot find anything.

Three rules made the numbers comparable:

- **The server reports its own peak.** The exact high-water mark comes from
  `/proc/self/status` (`VmHWM`) — the process's own number, not the parent's guess about it. Every
  report says which machine was measured, so a number without a machine is not a
  number.
- **A fresh server for every row.** The promise is about the peak, so every
  point is the peak of *that* point.
- **Two runs each.** The number is not one lucky run.

One thing to reproduce: measure the peak from `/proc/self/status` (`VmHWM`) on the server itself,
on a fresh server per point, and run each point twice. Any other peak number —
a parent's `ru_maxrss`, a shared container's `/proc/meminfo` — will give you a wrong answer.

**`VmHWM` on the server itself, a fresh server per point, two runs each: a
parent's `ru_maxrss` reported 418 MB and then 831 MB while the server's own peak sat
at 130–140 MB.**

## The curve is flat: the table you size a deployment from

Here is the rule first, because it is the one you size a deployment from:
**the peak is the same at 20 000/s and at 40 000/s (182 MB)**. The table
below was measured on a **2 vCPU Linux machine**, with the peak taken from
`/proc/self/status` (`VmHWM`), and **every row is a brand-new server** — so each row is that
point's own peak, not a running average. Read the second column for the cost
and the last column for what it fits. **The section after this one is where
the rule came from** — what it used to be, and the five fixes that changed
it.

The third column, "the engine holds", is **DuckDB's own share of the
memory** — the buffer it is holding, not the whole process. On a small box
most of the peak is not the engine at all: it is the collector's queue and the
pages the allocator kept.

| The rate offered | The peak RSS | The engine holds | What it fits |
| --- | --- | --- | --- |
| 5 000 /s | **110 MB** | 2 MB | the minimum tier, with 146 MB to spare |
| **10 000 /s** | **115 MB** | 2 MB | the minimum tier, with 141 MB to spare |
| **20 000 /s** (the tier's default) | **182 MB** | 3 MB | the minimum tier, with **74 MB to spare** |
| 40 000 /s | 182 MB | 3 MB | the minimum tier — and the box is at its ceiling |

The minimum tier's 256 MB promise is met at every rate on this table, and at
the tier's default rate of 20 000/s there are still 74 MB to spare. **Read
the machine in that sentence: these peaks come from a 2 vCPU box**, which is
the machine the memory rule was measured on. The single-core numbers in this
post are derived from it, not measured on it.

> **The curve is flat**
>
> 110 MB at 5 000 a second, 115 MB at 10 000, and **182 MB whether you offer 20
> 000 or 40 000**. From 5 000 to 10 000 the peak grows by one megabyte per 1 000 requests
> a second — **seven times flatter** than the rule it replaced, and it stops at
> the ceiling.
>
> So the old rule was not a law that got more accurate. **It was a description
> of a bug**: the peak grew with the traffic because the allocator kept every
> request's pages, and because the queue moved itself every time it grew. Fix
> those and the growth goes away.

**And a word about the other tables in this post, because they do not agree
with this one.** There are three tables of peaks, and they were measured
under three different conditions, so **they are not comparable side by
side**:

- **This table** is the current release, with the allocator's line set, on a 2
  vCPU Linux box. It is the one to size from.
- **The two-machine table** is the same release *without* the allocator's line
  — which is why its 5 000/s row reads 138 MB against this table's 110 MB.
- **The refusals table** is from **v0.4.0**, before the five fixes, so its
  peaks are the old ones. Its point is the refusals, not the peaks.

Each table says its own conditions at the top. If you are comparing two
numbers, check that they come from the same table first.

## How the flat curve was built: five fixes and the rule they replaced

This is the history, not the rule you should plan with — the rule is the table
above. **If you only want the conclusion, it is this: the memory stopped
growing with the traffic, five fixes did it, and the biggest fix was not where
anyone expected.** The first machine gave a clean line: **the peak ≈ 68 MB +
7.8 MB per 1 000 requests a second**. The engine was only 2–12 MB of it. The
rest was the collection path and the allocator.

One machine is an observation, not a law — two points cannot prove a rule, and
the two might be a coincidence. Measured on three machines with three
different CPUs, the rule held on all of them. At the same rate, they cost the
same memory. A stronger CPU did not mean less memory; it meant **the same
memory reached a higher rate**.

Then the search for where the memory actually went turned up five things. The
biggest was not where anyone would have guessed:

- **The queue moved every hit in it.** Growing a `VecDeque` copies the whole queue,
  so the longer the queue was, the more each request allocated — and the queue's
  length is exactly what the traffic rate decides. A push into a queue of 1 000
  rows cost **10 331 bytes**; into the new one, **1 054**.
- **There was no batch.** The writer only waited when the queue was empty, so
  one request was usually one DuckDB transaction. Now it waits for a full batch:
  **1 000 requests are 3 transactions, not 1 000** — and that is where the 17%
  of extra throughput came from, because the ceiling had been the CPU all along.
- **The payload was a tree.** The body was parsed into a `serde_json::Value` tree, copied into
  a map, and every field copied out of it again: **697 bytes** of tree per
  request, now **49**.
- **The channel lookup lowercased the referrer once per domain** — over a
  hundred times over the same string. **1 731 bytes** per request, now
  nothing.
- **The allocator kept the pages it took** instead of giving them back.
The curve that used to climb was five bugs, and the biggest one was the queue
moving itself: a push into a 1 000-row queue cost 10 331 bytes, and now costs
1 054.

## One line of the environment file gives back 23% of the peak

glibc keeps the pages of a freed *large* block instead of returning them to
the operating system: it expects to be asked for the same size again, which is
usually true and is not true here. The peak was therefore a high-water mark
that **never came back down**, even after the burst that caused it was over.

`MALLOC_MMAP_THRESHOLD_=65536` tells glibc to map anything over 64 KB instead of taking it from the heap,
so the pages go back to the OS as soon as the block is freed. Measured on the
same server, at the same rate, changing nothing else:

| The allocator | The peak | The change |
| --- | --- | --- |
| the default | 274 MB | — |
| `MALLOC_MMAP_THRESHOLD_=65536` | **210 MB** | **−23%** |
| `MALLOC_TRIM_THRESHOLD_=65536` | 222 MB | −19% |
| `MALLOC_ARENA_MAX=2` | 227 MB | −17% |

The cost is a syscall per large block: the pages come back, but the CPU pays
for them. Measured on the 2 vCPU box, that is **about 5% of the throughput**
— 19 724 → 18 665 requests a second. It is a knob, not a free win. The Docker
image sets it; a bare-metal deployment should set it in the environment file.

### Why the table above only believes Linux

On macOS the setting does nothing at all — that is Apple's allocator, not
glibc's — and the server is fine there, it just does not need the help. Which
is also why **the table only believes Linux**: the macOS peak is the
kernel's `ru_maxrss`, which counts the shared pages, and the same binary at 5 000
requests a second measured 104 MB in one round and 133 MB in the next. Linux
repeats to ±2 MB.

**`MALLOC_MMAP_THRESHOLD_=65536` is the one that works: 210 MB against 274 MB, for about 5% of the
throughput (19 724 → 18 665/s).**

## Same memory, different ceiling: the machine decides how much traffic you get

The same sweep, the same release, the same tool, back to back — on a 2 vCPU
AMD EPYC box and on a 10-core Apple M5. Neither column has the allocator's
line, so the two are the same variant and can be compared with each other.
Read the two columns against each other; the last row is what each machine
could actually serve.

| The rate offered | The 2 vCPU EPYC | The 10-core M5 |
| --- | --- | --- |
| 5 000 /s | 138 MB | 139 MB |
| 10 000 /s | 145 MB | 147 MB |
| 20 000 /s | 208 MB (the box served 19 656/s) | 246 MB |
| 40 000 /s | 210 MB (served 19 281/s) | 270 MB |
| **what the machine could serve** | about 19 700 /s | more than 40 000 /s |

**The memory a request costs is the same on both** — 138 MB against 139 MB
at 5 000 requests a second, 145 against 147 at 10 000. What differs is how
much traffic the box can take. So sizing a box is two questions: how much
traffic do you get, and can this machine take it?

Above the small box's ceiling the two columns stop being comparable: it never
served 20 000 requests a second, so it did less work, and its peak is lower
because it finished less — not because it was more frugal.

**And what about one core — the machine most people buy?** We did not
measure a single-core box directly, so here is the honest derivation: the
ceiling is set by how fast the CPU can parse requests, and the two measured
ceilings are **about 19 700/s on two cores** and **more than 40 000/s on
ten cores** — which is 19 700/s for two cores, or about 10 000/s per core,
with the ten-core box reaching its own limit before the CPU does. **One core
is therefore about 10 000 requests a second**, and over a real network, where
the memory costs about a fifth more, **about 8 000/s**. Treat that as a
number to plan with, not a measured one: the way to find your own is to set
the gate below it and read the refusals.

**Treat 10 000/s as derived, not measured: the two measured ceilings are 19
700/s on two cores and more than 40 000/s on ten.**

## The network takes about a fifth of the memory

Every number above was loopback traffic. The controlled measurement — the same
container, the same server, the same rate, the server restarted every time,
the generator inside the container and then out on the laptop over the public
internet (39 ms of round trip):

| The traffic | The three peaks | The worst |
| --- | --- | --- |
| loopback (the generator inside) | 215 / 207 / 206 MB | **215 MB** |
| the public internet (the generator outside) | 261 / 251 / 244 MB | **261 MB** |

**The network costs about 20% of the memory.** The mechanism is the latency,
not the traffic: over a wire with 39 ms of round trip, a request that arrives
is answered 39 ms later, and in those 39 ms the other requests keep arriving.
So the server is holding a whole batch of them in memory at once, where over
loopback it was holding one. More in memory at the same instant is a higher
peak. The tail follows: at 5 000/s over the internet **0.7% of the requests
timed out** (529 of 75 000), against zero over loopback.

This is why the numbers to run are **8 000/s on a 1 vCPU box** — for the
minimum tier and for the recommended one alike, because both are single-core
machines and the limit is the core: the memory figures were taken over
loopback, so they carry no margin, and the network takes about a fifth of it.
**30 000/s only holds on a multi-core box**; a 1 GB / 1 vCPU machine runs at
the same 8 000/s as a 512 MB one.

**261 MB over the public internet against 215 MB over loopback, and 529 of 75
000 requests timed out at 5 000/s.**

## Refusing traffic is a feature: 180 313 refusals and no memory growth

The server admits a fixed rate and turns the rest away with a `503` and a `Retry-After`.
Measured in a container, with the released binary and the minimum tier's 128
MB engine. The columns are: the rate offered, the peak, how many requests were
refused, and the queue depth at the end. Read the third column — that is the
point of the table.

**This table only covers the minimum tier.** There is no matching row for
the recommended tier, so read your own number off the CPU count instead: the
ceiling in this table is the gate's default of 20 000/s on the minimum tier,
and the same formula (20 000/s per 128 MB of the database's budget) gives the
recommended tier 40 000/s on the memory side — but over a real network on one
core, both come down to about 8 000/s.

**The variable that sets it is `SUMIMI_MAX_ADMIT_RPS`**, and it is on by default: the server
works it out from the memory it has, at **20 000 requests a second for every
512 MB of the machine**. So a 512 MB box gets 20 000/s and a 1 GB box gets 40
000/s without you doing anything. **On a single-core box, set it to 8 000**
— that is the number that holds over a real network, and it is the one number
in this post worth setting yourself:

```bash
# /etc/sumimi/sumimi.env — the systemd deployment
SUMIMI_MAX_ADMIT_RPS=8000
MALLOC_MMAP_THRESHOLD_=65536
```

**Where that file goes depends on how you run it.** Under systemd it is the
unit's `EnvironmentFile=`; under Docker Compose it is the `environment:` block. **Either way the server
has to be restarted for it to take** — the variables are read at start-up,
not per request.

Setting it to `0` turns the gate off, which is a bad idea on a small box: a
server that never says no is a server that runs out of memory. If the traffic
spikes, the gate is what keeps the memory where it is instead of taking the
box with it.

| The rate offered | The peak | Refused | The queue |
| --- | --- | --- | --- |
| 5 000 /s | 117 MB | — (none) | 0 |
| 10 000 /s | 157 MB | — (none) | 0 |
| 15 000 /s | 163 MB | — (none) | 0 |
| **20 000 /s** (the tier's default) | **208 MB** | — (none) | 0 |
| 30 000 /s | 220 MB | **180 313** | 0 |

**Every row in this table is from v0.4.0**, before the five fixes, so its
peaks are the old ones; the point of the table is the refusals.

Offering 30 000/s to a server limited to 20 000/s produces 180 313 refusals —
and the memory does not grow. The box is protected. The same thing happens
past a machine's ceiling: the EPYC served 19 700/s and refused the rest, and
its memory stopped growing rather than climbing.

**The gate is what protects the box: `SUMIMI_MAX_ADMIT_RPS=8000` on a single-core box turns a burst
into 503s instead of an out-of-memory kill.**

## The two traps that made the first numbers wrong

Both of these produced numbers that were wrong, and both had to be found
before the rule could be believed.

**The container read the host's `/proc/meminfo` and believed it had 7.7 GB at a 512 MB
limit; v0.4.1 reads the cgroup limit too, and the smaller of the two wins.**
Before you size the machine, run those three commands — the peak, the
heartbeat's counters, the refusals in the log — and they tell you where your
own machine stands.

### The container that thought it had 7.7 GB

The server sizes itself from the memory it can see. In a container it read `/proc/meminfo`
— which is the **host's** memory, not the container's. A container limited
to 512 MB believed it had 7.7 GB, sized the engine at 256 MB, set the gate at
40 000/s, and got OOM-killed. Fixed in v0.4.1: the cgroup limit is read too,
and the smaller of the two wins.

**An ordinary small site sits four to six orders of magnitude below the
ceiling; what fills a small box is the disk and the bots, not the request
rate.**

### The peak that was not the server's

`ru_maxrss` on Linux is **not** the child's peak: Linux does not reset it on `exec`, so
a child's high-water mark still carries the parent's resident set from the
moment of the fork. The load generator was a big process by the third
measurement, so its memory was reported as the server's. The same rate
measured **418 MB and then 831 MB** — while the server's own `VmHWM` sat at
130–140 MB the whole time.

The rule that came out of it: **the server reports its own peak**, in `/api/heartbeat`,
and that is the number to believe.

**Under 256 MB on the minimum tier and under 512 MB on the recommended tier
is what `VmHWM` should read; `dropped` above zero means the queue overflowed.**

## Three commands tell you whether these numbers apply to you

Three commands, on your own box, that tell you whether the numbers above apply
to you. None of them needs anything installed.

1. **The server's own peak, in one line.** The peak is the number to believe,
  and the server keeps it in its own `/proc` entry:

  ```bash
  cat /proc/$(pidof sumimi | awk '{print $1}')/status | grep VmHWM
  ```

  `VmHWM` is the high-water mark — the most memory the process has ever held. On the
  minimum tier it should sit **under 256 MB**; on the recommended tier, under
  512 MB. If it is above that, something on the box is yours, not the server's.
  **Do not read this number with `ps` or `top`** — that is the trap above, and it
  will give you a parent's number.

  **One catch: `pidof sumimi` can return two processes.** Under `sumimi service start` there is a supervisor
  and a server, and both are called `sumimi` — so the first pid may be the
  supervisor's, whose `VmHWM` is lower and tells you nothing about the server.
  **Take the server's pid from `sumimi service status`**, which prints it as `server:`:

  ```bash
  sumimi service status
  cat /proc/$(sumimi service status | awk '/^server:/ {print $2}')/status | grep VmHWM
  ```
2. **The same number, over HTTP, without touching the process.** The server
  publishes its own counters, and the queue depth is the one to watch:

  ```bash
  curl -s https://your-analytics.example.com/api/heartbeat
  ```

  It returns `ok`, `version`, `uptimeSeconds`, `queued`, `dropped` and `websites`. The **`queued` counter should sit
  near zero** — that is the events waiting to be written. The **`dropped` counter
  should be zero**: a non-zero number means the queue overflowed and the
  server shed the oldest buffered events, which means it was overloaded. If `dropped`
  is climbing, lower `SUMIMI_MAX_ADMIT_RPS`.

  The heartbeat also carries the memory itself: **`peakRssBytes` is the peak** — the same
  high-water mark the memory budgets are asserted against, and the number to
  believe — and `rssBytes` is what the process is holding right now. On Linux `peakRssBytes` is
  the exact `/proc` figure; elsewhere it is a lower bound.
3. **Whether you are near the ceiling, without measuring anything.** The server
  refuses what is over the gate with a `503` and a `Retry-After`:

  ```bash
  journalctl -u sumimi -n 200 | grep -i '503\|refused\|retry-after'
  ```

  **Refusals are not a fault** — they are the gate doing its job. If you see
  them, your traffic is above what you told the server to expect: either raise
  `SUMIMI_MAX_ADMIT_RPS` if the machine has room, or leave it and accept the refusals.

  **That command is for the systemd deployment.** Under the default `sumimi service start` the
  server's output goes to a file instead — `<instance dir>/service/log` — so read it there:

  ```bash
  grep -i '503\|refused\|retry-after' /var/lib/sumimi/service/log | tail -20
  ```

And if you want the memory the server reports rather than the one the kernel
sees, the `duckdbMemoryBytes` field in the same heartbeat response is the engine's own share.
It is **not** the whole process — it is the part of the footprint the engine
is holding, and the difference between the two is DuckDB's own working memory.

**Run those three commands before you size anything: the peak, the heartbeat
counters and the refusals in the log tell you where your own box actually
stands.**

## From 8 000 requests a second to your own traffic

"Eight thousand requests a second" is not a thing you can picture. Here is the
translation, and it is worth doing before you buy a bigger box.

**The table counts one request per visit** — a visit that carries page views
asks for proportionally more — and spreads the day's traffic evenly over
twenty-four hours.

| Your site | How many visits a day | That is, in requests a second | Against the 8 000/s ceiling |
| --- | --- | --- | --- |
| a tiny blog | 100 visits a day | 0.0012 /s | about a six-and-a-half-millionth |
| a personal blog | 500 visits a day | 0.0058 /s | about a one-and-a-half-millionth |
| a small site | 5 000 visits a day | 0.058 /s | about a hundred-and-forty-thousandth |
| a busy site | 100 000 visits a day | 1.16 /s | about a seven-thousandth |
| a busy hour | 10 000 visits in an hour | 2.8 /s | about a three-thousandth |

**An ordinary small site is nowhere near the ceiling.** A personal blog with
500 views a day asks for 0.006 requests a second, spread across twenty-four
hours; even if every one of them arrived in the same second, the server would
be using a rounding error of its budget. The 8 000/s number is not a target
you are failing to reach — it is the point at which the machine starts
refusing, and the distance between your site and that point is four to six
orders of magnitude.

What is *not* far away is the disk. At 500 visits a day the rows are 9 MB a
year with the cold tier (the layer the history lives in) on and 22 MB a year
without it (the arithmetic is in [the six claims](/blog/the-retrospective/)), so a small site will not fill a disk
either. The two things that do fill a small box are a crawler hitting you
thousands of times an hour, and a bot loop — and both of those show up in the
`queued` and `dropped` counters before they show up on the disk.

**At 500 visits a day the rows are 9 MB a year with the cold tier on and 22
MB without it; a crawler and a bot loop show up in `queued` and `dropped` first.**

## What you can take away from this

Here is the whole thing, with the caveats attached:

- **A 512 MB / 1 vCPU box** holds 20 000 requests a second on memory alone —
  measured on a 2 vCPU machine, 182 MB of the 256 MB it is promised, 74 MB to
  spare. Over a real network on one core, run it at **8 000/s**.
- **A 1 GB / 1 vCPU box** has twice the memory budget, so the ceiling doubles
  to 40 000/s on the memory side — but it is still one core, so over a real
  network it runs at the same **8 000/s** as the 512 MB box. **30 000/s only
  holds on a multi-core machine.**
- **The CPU is the limit, not the memory.** A 2 vCPU EPYC box served about 19
  700 requests a second and refused everything above it; the 10-core M5 served
  more than 40 000. **One core — the machine most people buy — works out at
  about 10 000/s, and about 8 000/s over a real network** (derived from the two
  measured ceilings, not measured directly). The gate has to be set *below* the
  machine's ceiling, not above it.
- **Your own site is far below all of these.** 500 views a day is 0.006
  requests a second — about a one-and-a-half-millionth of the ceiling. The
  distance between an ordinary site and the point where the machine starts
  refusing is four to six orders of magnitude.
- **The disk fills first.** 15 000 page views a second is 1.3 **billion** a
  day — at the 21 bytes a view our DuckDB tier needs (with the cold tier folding
  the history into Parquet; the same traffic was 30 GB a day at 23 bytes), that
  is **about 27 GB a day** of rows, or 10 TB a year. Keep the history you
  want, let the retention window and `sumimi prune` do the rest, and keep a backup. The
  full method, the four limits and the tables are in the [memory and capacity](/memory/) reference; the
raw reports are published in [benchmarks/](https://github.com/sumimi-dev/sumimi/tree/main/benchmarks) — including the ones that did not come out
the way we expected.

**The peak stopped growing with traffic: 182 MB at 20 000/s and 182 MB at 40
000/s, 74 MB to spare against the 256 MB promise.**

## Do this now: set one variable, then read the refusals

On a single-core box, put these two lines in the environment file your server
reads at start-up — under systemd that is `/etc/sumimi/sumimi.env`, the unit's `EnvironmentFile=`; under Docker
Compose it is the `environment:` block — and restart the server, because the variables
are read at start-up, not per request:

```bash
# /etc/sumimi/sumimi.env — the systemd deployment
SUMIMI_MAX_ADMIT_RPS=8000
MALLOC_MMAP_THRESHOLD_=65536
```

Then check the box once, with the two commands that need nothing installed:

```bash
curl -s https://your-analytics.example.com/api/heartbeat
journalctl -u sumimi -n 200 | grep -i '503\|refused\|retry-after'
```

`queued` near zero and `dropped` at zero means the box is where it should be; refusals in
the log mean the gate is doing its job; and `peakRssBytes` in the heartbeat is the peak
to believe — under 256 MB on the minimum tier, under 512 MB on the recommended
tier.

**`SUMIMI_MAX_ADMIT_RPS=8000` and `MALLOC_MMAP_THRESHOLD_=65536` in `/etc/sumimi/sumimi.env`, then restart: the variables are read at start-up.**

Related: [why a columnar engine](/blog/why-duckdb/) is the storage side of the same question — why one more page view
costs 55.6 bytes there and 4 750 bytes on a row store.

---

Sumimi / 数咪咪 is an independent open-source project. It is an open-source alternative to
      Umami and implements the Umami v2 HTTP API; no Umami assets are used. Licensed under the
      Apache-2.0 licence. Third-party names are referenced nominatively.