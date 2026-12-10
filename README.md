# Sumimi (数咪咪)

> **Self-hosted web analytics that fits on a cheap VPS.**
> **27.4× less disk than Umami out of the box — 57.5× with the cold tier on** ·
> **1.8× less than Plausible CE** · **20,000 requests a second inside a 256 MB budget**

Sumimi collects page views from your site and shows them in a dashboard. It is **one
binary and one directory** — no external database, no cloud account, no telemetry — and
it speaks the **Umami v2 HTTP API**, so the official Umami dashboard and tracker work
against it unchanged. `sumimi migrate umami --pg <url>` brings the data you already have
across.

> It was called **sumami** until v0.2.0. The old tracker URL (`/sumami.js`), the old
> environment variables (`SUMAMI_*`) and the old crates all still work — but the name
> is Sumimi now.

- **Rust + Axum + Tokio** — one self-contained binary, ~42 MB of RAM at rest.
- **Umami v2 compatible API** — the existing trackers and dashboards work unchanged.
- **Privacy first** — no cookies, no fingerprinting, **raw IP addresses are never
  stored**, DNT and Global Privacy Control are honoured, and the query string of
  collected URLs is stripped by default.
- **Four backends** — DuckDB by default; ClickHouse, PostgreSQL and SQLite are there
  when you have a reason. Same tables, same reports, same numbers.
- **An open-source, high-performance alternative to Umami.**

Version 0.8.0. It is `0.x`, so the API may still move; the tracker URL and the HTTP API
are the parts to watch.

---

## Why DuckDB: the numbers

The win is not the engine alone. Roughly half the gap is the columnar layout — a panel
reads one column across millions of rows and ignores the rest — and the other half is
that we keep **one fact table with no indexes on it**, where Umami keeps thirty.

One dataset, one machine, one round — 999,890 visits, 2,439,233 page views, 2,767,665
event rows — loaded into each engine and then read back.

| engine | on disk | per page view | bulk write | 100 small batches | summary | top pages |
|---|---:|---:|---:|---:|---:|---:|
| **Sumimi — DuckDB + Parquet cold tier** | **50.8 MB** | **21 B** | 35.1 s | **88.1 s** | 114 ms | 25 ms |
| Sumimi — DuckDB, hot tier only (a default install) | 121.4 MB | 50 B | **20.6 s** | 98.2 s | 87 ms | **10 ms** |
| Sumimi — ClickHouse | 65.7 MB | 27 B | 43.1 s | 1,025.2 s | 20 ms | 19 ms |
| Plausible CE (ClickHouse) | 92.3 MB | 38 B | 26.6 s | 889.5 s | **17 ms** | **17 ms** |
| Sumimi — SQLite | 1,072.0 MB | 439 B | **4.9 s** | **23.7 s** | 1,714 ms | 470 ms |
| Sumimi — PostgreSQL | 1,110.6 MB | 455 B | 11.0 s | 58.3 s | 1,860 ms | 295 ms |
| Umami v3 (PostgreSQL) | 3,406.0 MB | 1,396 B | 87.1 s | 112.2 s | 996 ms | 1,995 ms |

**The unit is the page view.** A visit is a session; on this dataset one visit carries
2.44 page views, so multiply your page views, not your visits. "100 small batches" is the
traffic-shaped write — the same rows split into 100 small writes. That is what your site
looks like while it is being visited, and it is the column that decides whether the
product feels slow.

**Every engine's numbers match the dataset's own ground truth** — 846,147 page views,
284,908 visitors, 347,013 sessions — except two honest exceptions: Plausible CE's visitor
count is an approximation (0.28% off), and its bounce rate and session duration follow
different rules, so those two are not comparable.

### Three readings of that table

**Against Umami — 27.4× less disk out of the box, 57.5× with the cold tier on.** Both
measured on a real Umami v2.20.2 PostgreSQL database, vacuumed before the measurement:
**12.1 GB**, 1,765 bytes a row. The same data in DuckDB's own file is 473.8 MB — 27.4×.
Sealed into Parquet shards — what the cold tier does — it is **225.6 MB**, 30.7 bytes a
row: **57.5×**. Two honest notes: the comparison rewrites Umami's 36-character UUIDs into
our own id layout, and stripping the indexes and the extra tables and comparing the row
data alone gives **4.6×** — that is the floor of the claim.

In the benchmark round above it is 50.8 MB against 3,406 MB — **67×** — with the summary
answering 8.7× faster (996 ms → 114 ms) and the top-pages report 80× faster
(1,995 ms → 25 ms).

**Against Plausible CE — 1.8× less disk, 10× faster on the write path.** 92.3 MB against
50.8 MB, and the traffic-shaped write takes 88 seconds against 889. Plausible's own reads
are the fastest in the table (17 ms) — that is what the cold tier buys, and it is a
trade, not a free win.

**Two calibers, kept apart.** The multiples above compare **whole databases** (total
bytes ÷ page views), which carry the fixed overhead. The **marginal** cost of one more
page view — the slope, which is what next month's traffic costs — is 4,750 bytes on
PostgreSQL against 55.6 on DuckDB: **85× on synthetic data, about 50× on a real site**,
depending on how much your URLs and titles repeat. Two questions, two answers.

### Where the bytes go

**A row store is the wrong shape for this data.** A panel reads one column across millions
of rows and ignores the rest; a row store keeps whole records because records get read
whole. It also carries a cost per row — a header, a null bitmap, alignment — plus the
indexes, where a column store needs none of them. Measured on a real 100,000-page-view
Umami dataset: **68% of the space was indexes**. On the 12.1 GB install above it is 83%.
A B-tree entry costs 50–70 bytes whether the value in it is unique or repeated a million
times.

**One fact table, no indexes on it.** Umami keeps session attributes in a separate
key-value table — one row per attribute per session — and event properties in an EAV
table (one row per property per event). Both are tables of mostly-repeated short strings,
and both are written out again for every page view. Sumimi derives the session and the
visitor from the event table and stores neither.

**The sort key.** The rows are ordered by day, then `visit_id` (our name for a session),
then `event_id`, so the rows of one visit land next to each other — **99.9% of visits are
contiguous** in the cold tier. That is what makes the compression work: the same key is
worth **8.5%** of the cold-tier file, and about 1.6% of a DuckDB file of its own. The
order is a design decision, not a knob: the day comes first because a partition boundary
has to be a day.

**The cold tier.** Older days are sealed into Parquet shards beside the data file; the
reports read the hot file and the shards as one table. It is **58% less disk** for a
slower read — the summary 1.3×, the top-pages report 2.5×. A tight disk wants it on, a
panel that must be fast wants it off. **It is off by default**
(`SUMIMI_COLD_INTERVAL_SECS=0`); set it to `3600` and the tier is sealed every hour.
That one variable is the difference between 27.4× and 57.5×.

**One file per site.** A query for one site reads that site's rows and not everybody's.
Measured on ten sites of a million rows each: the summary went from 27.7 ms to 14.4 ms,
the breakdown from 4.8 ms to 0.6 ms, and the buffer manager from 211 MB to 39 MB.

### What the numbers do not say

- Umami's schema carries more than ours — its field set is 3.3× ours on the same traffic
  — so part of the gap is that shape, not only the engine.
- The competitor comparison runs from a harness in the private repository, so the public
  repo carries the memory sweeps, not this table. The times came from a 16-core Mac that
  was **not idle**; the same question in two runs differs by 15–38%. Read the time
  columns as orders of magnitude, and the byte counts as exact — the bytes are what they
  are.
- The cold tier's disk win is paid for in read latency, which is why the table above
  keeps both rows for DuckDB.
- The method, the machine and the limits of every number are in the blog posts —
  [why a columnar store](https://sumimi.dev/blog/why-duckdb/),
  [why four backends](https://sumimi.dev/blog/why-four-backends/),
  [how much traffic](https://sumimi.dev/blog/how-much-traffic/).

---

## What it does to a small box

| tier | the machine | DuckDB's ceiling | the **whole process** must stay under |
|---|---|---:|---:|
| **minimum** | 1 vCPU / 512 MB | 128 MB | **256 MB** |
| **recommended** | 1 vCPU / 1 GB | 256 MB | **512 MB** |

DuckDB gets a quarter of the machine's RAM, never more than 256 MB: its own default is
80% of RAM, which on a 512 MB box is 410 MB — enough to leave the operating system
nothing. The limit caps the *buffer*, not the data: long queries stream and spill to
disk.

The promise is checked, not hoped for. A daily CI job measures the exact high-water mark
on Linux and fails when the process goes over its tier's ceiling.

One request is one beacon — a page view. The table below is the peak RSS of a **fresh
server** per row, taken from `/proc/self/status` (`VmHWM`), on a 2 vCPU Linux machine,
two runs each:

| offered rate | peak RSS | the engine holds | what it fits |
|---|---:|---:|---|
| 5,000/s | 110 MB | 2 MB | the minimum tier, 146 MB to spare |
| 10,000/s | 115 MB | 2 MB | the minimum tier, 141 MB to spare |
| **20,000/s (the default admission rate)** | **182 MB** | 3 MB | the minimum tier, 74 MB to spare |
| 40,000/s | 182 MB | 3 MB | the minimum tier — and the box is at its ceiling |

Two things to read here. The peak stops climbing with the traffic rate: the memory a
request costs is not a property of the request, it is a property of the churn. And the
rate limit in front of the collector is a **gate** — the server admits that many requests
a second and refuses the rest with a 503 — so the curve is flat above it because the
excess is refused, not because the traffic is free.

Those peaks are loopback on two cores. **One core works out at about 10,000 requests a
second, and about 8,000 over a real network** — that is the number to plan with, and the
one worth setting yourself:

```bash
SUMIMI_MAX_ADMIT_RPS=8000     # a single-core box on a real network
```

Over a real network the same rate costs about a fifth more memory; that was measured
before the five fixes below and has not been re-measured end to end, which is one of the
reasons the default is worth setting by hand.

---

## Four backends, one shape

All four store the same tables, run the same reports and answer with the same numbers —
the conformance tests compare each of them, field by field, against the truth the dataset
computes for itself. Changing backend is not a rewrite; it is another engine reading the
same rows. The table above is the price of each one.

**Most people should use the default.** The other three exist because some of you already
run that database.

- **DuckDB — the default.** One file, no server to run: installing it gives you an
  executable and a directory, no database process to babysit, no port, no connection
  string. It is the **smallest on the disk** and the **fastest on the write path**
  (88 seconds against ClickHouse's 1,025), which is what decides whether the product feels
  slow while your site is being visited. Its cost is memory, and the bill shows where you
  can see it: DuckDB's memory grows with the range of an aggregate, so the limit is set
  explicitly (`SUMIMI_DUCKDB_MEMORY_LIMIT` — a quarter of the machine's RAM, never more
  than 256 MB).
- **ClickHouse — when reads are the pain.** The summary answers 4.3× faster than DuckDB's
  hot tier (20 ms against 87 ms). Its small-batch writes are 11.6× slower (1,025 s
  against 88 s), which is why it is not the default: the collector — the ingest path — is
  write-first.
- **PostgreSQL — when you already run one.** If the box already has a cluster, this saves
  you from installing a second database. It costs **21.9×** the disk of DuckDB with the
  cold tier, and its summary reads **16× slower** (1,860 ms against 114 ms).
- **SQLite — when you want an ordinary file.** Other tools can open it, and the SQLite
  file also holds the instance's management metadata. It has the fastest writes of the
  four (4.9 s bulk, 23.7 s in small batches) and the slowest reads — 21× the disk and
  **15×** the summary latency of DuckDB.

One backend-specific caveat: **the cold tier is a DuckDB feature.** PostgreSQL and SQLite
have no cold read path — sealing old days into shards there makes the reports return
zero for those days — so the cold tier stays off for them.

How to pick: the disk is not your problem but "the panel takes a moment to open" is —
that is ClickHouse's job. You want one file and no server — that is DuckDB's. You already
run PostgreSQL — use it. You want something other tools can open — SQLite.

---

## Who it is for — and who it is not

**For** one person or a small team, a few sites, a cheap VPS, cookieless page-view
analytics, and a disk that has to stay small.

**Not for** teams that need Umami's hourly pre-aggregation (Umami has it; we do not),
multi-writer high availability, or a hosted dashboard someone else runs. "Umami v2
compatible" means the tracker and the dashboard work against Sumimi — it does not mean
feature parity.

**Against Plausible CE** specifically: Plausible CE ships a full product — accounts,
teams, a dashboard — while Sumimi is one instance you run yourself. What you get is the
disk and the write path; what you give up is the visitor count's exactness (Plausible's
is an approximation) and the rest of its product.

---

## Install

### Docker — the default

One command, one volume, one container. The image carries the executable, the dashboard
frontend and the documentation — the same bundle the release archive ships.

```bash
docker run -d --name sumimi \
  --restart unless-stopped \
  --memory 512m \
  -p 3000:3000 -p 443:443 \
  -v sumimi-data:/data \
  -e SUMIMI_SSL_DOMAIN=stats.example.com \
  -e SUMIMI_SSL_EMAIL=you@example.com \
  -e SUMIMI_COLD_INTERVAL_SECS=3600 \
  ghcr.io/sumimi-dev/sumimi:latest
```

Or with compose, which is the same thing in a file:

```bash
docker compose up -d
```

The container runs as an unprivileged user (uid 10001) and reads its **own** memory limit
rather than the host's, so a container limited to 512 MB sizes itself for 512 MB. The
dashboard frontend is served by the container itself (`SUMIMI_APP_URL=/app`), so the whole
thing works with no outbound request at all. The allocator is already set
(`MALLOC_MMAP_THRESHOLD_=65536`), which is worth 12% to 21% of the peak — more than any
other setting in the file.

> The image is published on every release tag. The v0.8.0 build failed on a stale lock
> file, so `:latest` still holds v0.7.0 — build it yourself for the current release; it
> takes a while the first time, because DuckDB is compiled from source:
>
> ```bash
> docker build -t sumimi:local .
> docker run -d --name sumimi -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

**What each part is for:**

| the part | what it does |
|---|---|
| `--restart unless-stopped` | Docker brings the container back when it dies. Outside Docker the same job is done by the supervisor — the server is restarted, not left dead. |
| `--memory 512m` | The container's own limit. The server reads it and sizes itself from it, so a 512 MB container behaves like a 512 MB box. |
| `-v sumimi-data:/data` | The instance directory: the events, the accounts, the certificates. The one thing to back up, and the one thing to keep when you move the server. |
| `-p 3000:3000` | The dashboard and the API. Put a reverse proxy in front of it if you want the public port to be 443 only. |
| `-p 443:443` | Needed for the certificate: Let's Encrypt's TLS-ALPN-01 challenge has to reach the process. Leave it out only if you terminate TLS somewhere else. |
| `SUMIMI_SSL_DOMAIN` | The domain the certificate is issued for. It has to point at this host. Leave it out and the server speaks plain HTTP. |
| `SUMIMI_COLD_INTERVAL_SECS=3600` | Turns the cold tier on: older days are sealed into Parquet shards, and the disk halves. This is the difference between 27.4× and 57.5× less disk than Umami. |

### One file — no container runtime

If you would rather not run a container, the whole product is one executable. DuckDB is
linked statically: its engine is compiled into the binary, so there is no `libduckdb.so`
to ship, no `LD_LIBRARY_PATH` to set and no loader configuration to do.

```bash
mkdir sumimi && cd sumimi
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
ls -l
```

You get `sumimi`, the `sumimi-server` and `sumimi-client` symlinks to it, `js/`, `docs/`
and `extensions/` (the DuckDB httpfs extension, for a remote cold tier). The same two
commands work for macOS (`sumimi-macos-arm64.tar.xz`, `sumimi-macos-amd64.tar.xz`). The
Windows archives carry the release in their name and have no unversioned alias:
`sumimi-v0.8.0-Windows-x86_64.zip`.

```bash
./sumimi serve --dir ./sumimi --port 3000
```

**Running it as a service** — no systemd, no root, no init script. The server runs under a
supervisor: a second process that owns it and restarts it when it dies. With a domain, it
asks Let's Encrypt for its own certificate and renews it in the background:

```bash
sumimi service start --dir ./sumimi \
  --domain stats.example.com --email you@example.com
sumimi service status --dir ./sumimi
sumimi service stop --dir ./sumimi
```

Or from crates.io — **the crates are published for the 0.3.x line**, so `cargo install sumimi`
gives that one, not the release above:

```bash
cargo install sumimi            # the server and the client, one binary
sumimi serve --dir ./sumimi --port 3000
```

The crates are `sumimi` (the binary), `sumimi-service` (the library) and
`sumimi-cli` (the client). They are Apache-2.0.

### Build from source

```bash
git clone https://github.com/sumimi-dev/sumimi
cd sumimi
cargo build --release          # the first build compiles DuckDB: be patient
```

The result is **one** executable in `target/release/`: `sumimi`. It is both the server and
the client — `sumimi serve …` starts the server, `sumimi summary …` reads the data —
because both halves share the schema, the metric definitions and the query code.

### After you install

- **Nothing is deleted automatically.** `SUMIMI_RETENTION_DAYS` defaults to 0, which keeps
  everything; set it, then run `sumimi prune`, and old data leaves on its own.
- **Back up the instance directory.** One directory copy is the whole story — copy it with
  the server stopped, because DuckDB's write-ahead log is part of the file.
- **The dashboard frontend is served from a CDN** unless you set `SUMIMI_APP_URL=/app`. The
  Docker image sets it for you; a bare-binary install does not, and does make outbound
  requests for the frontend.

## First run

An instance is a **directory**: the events, the accounts and the rest live inside it, so
backing it up, moving it and deleting it are one operation on one path.

```
sumimi/
├── data.duckdb          the sites and the bookkeeping
├── data.duckdb.sites/   the events — one file per site
│   └── s_<id>_<hash>.duckdb
├── instance.sqlite      the accounts, the log, the imports, the cache
├── logs/                the server's log files
└── jwt-secret           the signing secret
```

The first run creates the admin account and prints its password **once**. Then:

```bash
# create a website
TOKEN=$(curl -s -X POST http://localhost:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"<the printed password>"}' | jq -r .token)

curl -s -X POST http://localhost:3000/api/websites \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{"name":"My Blog","domain":"example.com"}'
```

Put the tracker on your site:

```html
<script defer src="http://localhost:3000/sumimi.js" data-website-id="<website-id>"></script>
```

Open <http://localhost:3000/> for the dashboard, <http://localhost:3000/docs/> for the docs.

## The tracker, typed

```bash
deno add jsr:@ljh/sumimi         # or: npm install @sumimi/tracker
```

```ts
import { init } from "@sumimi/tracker";

const sumimi = init({ website: "<website-uuid>" });
sumimi.track("signup", { plan: "pro" });
```

The tracker itself is still one file of plain JavaScript, compiled into the server binary
and served at `/sumimi.js` — the package injects it and hands the calls over.

## The analytics, as tools an agent can call

```bash
sumimi mcp --url http://127.0.0.1:3000 --token '...'   # or: --db ./sumimi/data.duckdb
```

`sumimi mcp` speaks the [Model Context Protocol](https://modelcontextprotocol.io)
over stdio, with **three tools**: `sumimi_report` (the numbers), `sumimi_record`
(log an event) and `sumimi_ask` (ask a question in plain language). There are **no
administrative write tools** — nothing creates a website, changes a setting or erases
anything; `sumimi_record` writes only events, into the site you name.

## The CLI

```bash
sumimi websites                              # local database
sumimi summary <website-id> --from 7d       # or --url https://analytics.example.com
sumimi pages <website-id> --from 24h
sumimi export <website-id> pages --format csv
sumimi gsc import gsc.csv --website <id>    # a Search Console export
```

The same commands work against a local `.duckdb` file and against a running server
(the admin account is used to log in). See `service/docs/cli/`.

## The repository

| Path       | What it is                                                        |
| ---------- | ----------------------------------------------------------------- |
| `service/` | The server: collection API, stats API, auth, the writer, TLS.     |
| `cli/`     | The client library (`sumimi-cli`); its commands are in the `sumimi` binary. |
| `sumimi/`  | The facade crate: the server and the client as one library.       |
| `tracker/` | The tracker package — `@sumimi/tracker` on npm, `@ljh/sumimi` on JSR. |
| `js/`      | The dashboard frontend. The tracker is in `service/js/`.            |
| `service/docs/` | The website and documentation — in the binary, so it travels with it. |

[`AGENTS.md`](AGENTS.md) is the design document: architecture, API contract, privacy
rules, and the conventions every change has to follow.

## Development

```bash
cargo test                                  # unit + integration tests
cargo clippy --all-targets -- -D warnings
cargo run -p sumimi -- serve --dir ./dev --port 3000
cargo run -p sumimi -- --db ./dev/data.duckdb summary <website-id>
```

`AGENTS.md` §7 lists the whole workflow.

## HTTPS without a reverse proxy

```bash
sumimi serve --dir /var/lib/sumimi \
             --ssl example.com --ssl-email you@example.com
```

The server obtains a Let's Encrypt certificate over ACME and renews it on its own.
The challenge is TLS-ALPN-01, so port 443 has to reach Sumimi directly; behind a
proxy that terminates TLS, let the proxy manage the certificate instead.

## What is in the release

```
sumimi             one binary: the server (`sumimi serve`) and the client (`sumimi summary`)
js/                the dashboard frontend (the tracker is compiled into the binary)
docs/              the documentation site
extensions/        the DuckDB httpfs extension, for a remote cold tier
LICENSE NOTICE
```

The binary is self-contained (DuckDB is compiled in) — copy one file, run it.
The dashboard frontend is served from a CDN by default, so the backend never ships it.

## Try it

```bash
sumimi serve --db ./demo.duckdb --port 3000   # prints the admin password once
sumimi seed --db ./demo.duckdb --days 30       # synthetic traffic (stop the server first)
```

Open <http://localhost:3000/> and sign in.

## Documentation

The full documentation is served by the server at `/docs`, and published at
[sumimi.dev](https://sumimi.dev/).

## 中文

[README.zh-CN.md](README.zh-CN.md) is the same content in Chinese.

## Licence

**Apache-2.0** — see [LICENSE](LICENSE) and [NOTICE](NOTICE).

Apache-2.0 rather than MIT because it grants an explicit **patent licence** to the
contributors, and because it is a licence a company's legal department already knows.
The versions published before 2026-11-04 were MIT; that grant stands for them, and
everything since is Apache-2.0.

Third-party software used by Sumimi keeps its own licence: DuckDB (MIT),
Axum / Tokio / Hyper (MIT / Apache-2.0), rustls (Apache-2.0 / ISC / MIT).
