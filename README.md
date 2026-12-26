# Sumimi (数咪咪)

> **Web analytics that runs on a $5-a-month VPS.**
> **57.5× less disk than Umami — the same traffic, 12.96 GB against 225.6 MB.**

Every analytics tool eventually hits the same two walls. The disk fills up and never gives the
space back, because traffic only ever grows. And every click on the dashboard re-aggregates
the whole history, so the panels start to stutter, and then to wait.

Sumimi is the same service on a **columnar engine** compiled into the binary: one executable,
one directory. No database server, no Redis, no cloud account, no telemetry. The HTTP API is
**Umami's**, so the dashboard and the tracker you already have keep working unchanged.

- **57.5× less disk than Umami.** The same traffic in a live Umami PostgreSQL database takes
  **12.96 GB**; here it takes **225.6 MB** — the older days are sealed into a compact
  Parquet archive on their own, and the reports read both sides as one table. On a 20 GB
  disk running a few small sites, the 1.25 years of history that used to fill it now take
  seventy-two years: the disk stopped being the thing you have to think about.
- **Panels that open in milliseconds.** The query that took a second in the panel takes
  milliseconds here — the engine reads the one column the panel needs and ignores the rest.
- **20,000 requests a second inside 256 MB.** It runs on a 512 MB box: the $5-a-month VPS you
  already pay for. The whole process stays under 512 MB, and CI checks that every day.
- **Your Umami data comes with it.** `sumimi migrate umami --pg <url>` brings the history
  across; the dashboard and the tracker do not change at all.
- **Privacy first.** No cookies, no fingerprinting, raw IP addresses are never stored — and
  the dashboard can be served by the server itself, so the instance makes no outbound call
  that carries your data away.

---

## Install

### Docker — one command

```bash
docker run -d --name sumimi \
  --restart unless-stopped \
  --memory 512m \
  -p 3000:3000 \
  -v sumimi-data:/data \
  ghcr.io/sumimi-dev/sumimi:latest
```

Open <http://localhost:3000/> and sign in as **admin** — the password is in the log, printed
once:

```bash
docker logs sumimi | grep password
```

One volume is the whole instance — the events, the accounts, the certificates. Back it up by
copying it.

Add `-e SUMIMI_SSL_DOMAIN=stats.example.com -e SUMIMI_SSL_EMAIL=you@example.com -p 443:443`
and the server asks Let's Encrypt for its own certificate — no certbot, no renewal cron, no
reverse proxy to set up before the first page view.

> The image is published on every release tag. If the pull is refused, or the image is older
> than the release you want, build it yourself — it takes a while the first time, because
> DuckDB is compiled from source:
>
> ```bash
> docker build -t sumimi:local .
> docker run -d --name sumimi --memory 512m -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

### Or one file

```bash
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
./sumimi serve --dir ./sumimi --port 3000
```

DuckDB is compiled into the executable: one file to copy, nothing to install beside it. The
**instance directory is `--dir`** — the events, the accounts and the rest live inside it.

The engine inside is **DuckDB 2.0.1**, with **Parquet** and **JSON** compiled in — so
the cold tier and the reports need nothing from the network. The extensions DuckDB ships
apart from those (`httpfs`, for reading an object store) are **fetched the first time they
are used**, and that download is the only thing the instance asks the internet for.

### Or from source

```bash
git clone https://github.com/sumimi-dev/sumimi && cd sumimi
cargo install duckdbx-cli   # the tool that takes the engine
.x-cmd/build                 # 1m45s, not 20 minutes
```

The engine is compiled once per target and published by
[duckdbx](https://github.com/sumimi-dev/duckdbx); `.x-cmd/build` takes it, checks its
bytes against the hash the release says, and links it. Compiling DuckDB's C++ here is
**91% to 95% of a build** — 11.5 to 20.8 minutes — which is why the build takes the
engine instead. The whole procedure is in [AGENTS.md](AGENTS.md).

### Put the tracker on your site

Create a website in the dashboard and copy its id:

```html
<script defer src="http://your-server:3000/sumimi.js" data-website-id="<website-id>"></script>
```

### Coming from Umami

```bash
sumimi migrate umami --pg postgres://user:pass@host:5432/umami
```

The API does not change, so the official Umami dashboard and tracker work against Sumimi as
they are.

---

## Four storage backends, one shape

Same tables, same reports, same numbers — the engine behind them is yours to pick.

- **DuckDB** (the default) — one file, no server to run, the smallest on the disk and the
  fastest on the write path.
- **ClickHouse** — when reads are the pain: a summary answers 5.7× faster.
- **PostgreSQL** — when you already run a cluster and do not want a second database.
- **SQLite** — when you want an ordinary database file other tools can open.

Every number, with the machine it was measured on, is in the blog: [why a columnar
store](https://sumimi.dev/blog/why-duckdb/), [why four
backends](https://sumimi.dev/blog/why-four-backends/), [how much traffic a small box
takes](https://sumimi.dev/blog/how-much-traffic/), and [why you would leave
Umami](https://sumimi.dev/blog/leaving-umami/). The documentation is at
[sumimi.dev](https://sumimi.dev/).

## Licence

**Apache-2.0** — see [LICENSE](LICENSE) and [NOTICE](NOTICE).

## 中文

[README.zh-CN.md](README.zh-CN.md) is the same thing in Chinese.
