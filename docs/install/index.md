---
title: Install Sumimi — one command, one file
description: Install Sumimi with Docker in one command, or as a single self-contained executable. It gets its own Let's Encrypt certificate and restarts itself when it dies.
og_description: Install Sumimi with Docker in one command, or as a single self-contained executable. It gets its own Let's Encrypt certificate and restarts itself when it dies.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: Two ways to run it: a container, or one file. Either way you get the same server — and
              either way it asks Let's Encrypt for its own certificate, so there is no certbot, no
              renewal cron and no reverse proxy to set up before the first page view.
heading: Install
nav: Install
article: docs-body
---

## 1. Docker — the default {#1-docker--the-default}

One command, one volume, one container. The image carries the executable, the
dashboard frontend and this documentation — the same bundle the release
archive ships.

```
docker run -d --name sumimi \
  --restart unless-stopped \
  -p 3000:3000 -p 443:443 \
  -v sumimi-data:/data \
  -e SUMIMI_SSL_DOMAIN=stats.example.com \
  -e SUMIMI_SSL_EMAIL=you@example.com \
  ghcr.io/sumimi-dev/sumimi:latest
```

What each part is for:

| The part | What it does |
| --- | --- |
| `--restart unless-stopped` | Docker brings the container back when it dies. This is the same job the supervisor does outside Docker — the server is restarted, not left dead. |
| `-v sumimi-data:/data` | The instance directory: the events, the accounts, the certificates. This is the one thing to back up, and the one thing to keep when you move the server. |
| `-p 3000:3000` | The dashboard and the API. Put a reverse proxy in front of it if you want the public port to be 443 only. |
| `-p 443:443` | Needed for the certificate: Let's Encrypt's TLS-ALPN-01 challenge has to reach the process. Leave it out only if you terminate TLS somewhere else. |
| `SUMIMI_SSL_DOMAIN` | The domain the certificate is issued for. It has to point at this host. Leave it out and the server speaks plain HTTP. |

Or with compose, which is the same thing in a file:

```
docker compose up -d
```

The container runs as an unprivileged user (uid 10001) and reads **its own**
memory limit rather than the host's, so a container limited to 512 MB sizes
itself for 512 MB. The dashboard frontend is served by the container itself
(`SUMIMI_APP_URL=/app`), so the whole thing works with no outbound request at all. And the
allocator is already set (`MALLOC_MMAP_THRESHOLD_=65536`), which is worth **12% to 21% of the peak** —
the same setting, listed below with the sign the peak moves by.

> If the pull is refused, or the image is older than the release you want — build it yourself
>
> The workflow that publishes the image is in the repository
> (`.github/workflows/publish-container.yml`) and runs on every release tag. If
> the pull is refused, or the image is older than the release you want, build it
> yourself — it takes a while the first time, because DuckDB is compiled from
> source:
>
> ```
> docker build -t sumimi:local .
> docker run -d --name sumimi -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

## 2. The binary — no container runtime

If you would rather not run a container, the whole product is one executable.
DuckDB is linked **statically**: its engine is compiled into the binary, so
there is no `libduckdb.so` to ship, no `LD_LIBRARY_PATH` to set and no loader configuration to do.

### Get the release archive

| File | What it is |
| --- | --- |
| `sumimi` | The one executable: the analytics server (collection API, statistics API, authentication, the dashboard shell and the tracker) and the analysis CLI. A self-contained executable — DuckDB is compiled into it. `sumimi serve …` runs the server, every other subcommand is the analyser. |
| `sumimi-server` `sumimi-client` | Symlinks to `sumimi`, for people who prefer the explicit name. The program decides its mode by the name it was invoked under, so `sumimi-server serve` and `sumimi-client summary` both work. There is nothing extra to download. |
| `js/` | The dashboard frontend files: `sumimi-app.js` and `sumimi.css`. There is **no tracker** in this directory — the tracker is compiled into the server binary and always served by the backend at `/sumimi.js`. The frontend is served from a CDN by default, and from here when you set `SUMIMI_APP_URL=/app`. |
| `docs/` | This documentation site, served by the server at `/docs`. |

### Linux (x86-64)

```
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
ls -l
```

You should now see `sumimi`, the `sumimi-server` and `sumimi-client` symlinks, `js/` and `docs/`.

**What the Linux binaries need:** a C library of glibc 2.38 or newer, and a
C++ runtime from GCC 12 or newer (`GLIBCXX_3.4.30`). That means Ubuntu 24.04, Debian 13 and
Fedora 39 or newer. **On an older distribution the program will not start**,
and it says which version it wanted — use the [container image](../blog/the-linux-floor/) there instead, it brings its
own libraries. The [article on the floor](../blog/the-linux-floor/) has the two commands that check a binary, and why we
took this path.

### macOS (Apple silicon)

```
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-macos-arm64.tar.xz | tar xJ
```

The same layout, and the same rule: the executables are self-contained on
macOS too, so there is nothing to copy next to them.

### Windows

The Windows archives are `tar.xz` like the other platforms — Windows has `tar` built
in.

```
# the x86-64 build; the ARM64 one is sumimi-windows-arm64.tar.xz
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-windows-amd64.tar.xz -o sumimi.tar.xz
tar xJf sumimi.tar.xz
```

The archive holds `sumimi.exe`, the `js/` directory and the licence files. The
documentation is on [sumimi.dev/docs](https://sumimi.dev/docs); an instance serves it from a `docs/` directory beside the
executable, if there is one. There are no `sumimi-server` / `sumimi-client` symlinks on Windows — run
`sumimi.exe serve` for the server and the other subcommands for the CLI.

### Build from source

If you would rather compile it — to match an unusual architecture, for example
— you need a Rust toolchain. The first build compiles DuckDB from source and
takes a while; afterwards it is quick.

```
git clone https://github.com/sumimi-dev/sumimi.git
cd sumimi
cargo build --release
# the executable lands in target/release/sumimi
```

### Install the executable

```
# the one executable: the server and the analysis CLI
sudo install -m 0755 sumimi /usr/local/bin/

# optional: the explicit-name symlinks, if you prefer them
sudo ln -sf /usr/local/bin/sumimi /usr/local/bin/sumimi-server
sudo ln -sf /usr/local/bin/sumimi /usr/local/bin/sumimi-client

# optional: the js/ and docs/ directories, for the dashboard frontend
# served by the backend itself and for the docs site at /docs
sudo install -d -m 0755 /opt/sumimi
sudo cp -r js docs /opt/sumimi/
```

The `js/` and `docs/` directories are optional. You need `js/` only if you serve the
dashboard frontend from the backend yourself (`SUMIMI_APP_URL=/app`); by default it comes from a
CDN. `docs/` is this documentation site, served at `/docs`. The tracker at `/sumimi.js` is
compiled into the server binary, so it is available either way.

> Want a smaller binary instead?
>
> There is an optional dynamic build: `make build-small` links the prebuilt
> DuckDB library instead of compiling it in, which gives you a noticeably
> smaller executable — at the price of one extra file to ship. In that case
> `libduckdb.so` (or `libduckdb.dylib` on macOS) has to sit next to the binary,
> and the loader has to be told where to find it. The default release is static,
> so this only matters if you build from source.

## 3. Run it — as a service, without root

`sumimi service start` runs the server under a **supervisor**: a second process that owns the
server and restarts it when it dies. Two processes, because a process that the
kernel kills — the OOM killer, a segfault — cannot restart itself, and the
promise is that a traffic spike does not take the whole machine down.

There is nothing to install for it. No systemd unit, no init script, no root:
the supervisor is the same executable, started in its own process group, and
everything it owns lives inside the instance directory — so it runs as the
user who installed it.

```
# start it, with a domain: the certificate is issued for it
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com

# what is it doing?
sumimi service status --dir ~/sumimi

# stop it
sumimi service stop --dir ~/sumimi
```

The four commands are the whole interface:

| Command | What it does |
| --- | --- |
| `sumimi service start` | Starts the supervisor, which starts the server. It refuses to start twice. |
| `sumimi service status` | Whether it is running, for how long, how many times it has been restarted, where the log is. |
| `sumimi service stop` | Asks the server to shut down gracefully — the writer flushes, the instance store is checkpointed — and waits for it. |
| `sumimi service restart` | Stops it and starts it again, with the same arguments. |

The instance directory holds the data and the state:

```
~/sumimi/
├── data.duckdb          the sites and the bookkeeping
├── data.sites/          the events — one file per site
│   └── s_<site>.duckdb
├── instance.sqlite      the accounts, the log, the imports, the cache
├── acme/                the TLS certificate cache
├── jwt-secret           the signing secret
└── service/
    ├── status.json       the state of the service, rewritten every heartbeat
    ├── log               the server's output
    └── stop              the stop request
```

The server's output goes to `service/log`, so `tail -f` on it is the log. If the server keeps
dying, the supervisor says so in the status (`restarts`) and gives up after five
failures in a row rather than restarting a broken thing forever.

> Prefer systemd, or want to see the server in the foreground?
>
> Both are fine. `sumimi serve --dir ~/sumimi --domain stats.example.com` runs
> the server in the foreground, and the [self-hosting guide](../self-host/) has
> a systemd unit for the people who want their server managed by the system.

## 4. The certificate

This is the part that usually takes the longest on a cheap VPS, so Sumimi does
it itself. With a domain, the server asks **Let's Encrypt** for a
certificate over ACME and renews it in the background — no certbot, no renewal
cron job, no `acme.sh`, no reverse proxy whose only job is TLS.

```
# in the foreground
sumimi serve --dir ~/sumimi --ssl stats.example.com --ssl-email you@example.com

# or as a service
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com
```

Two things have to be true: the domain has to point at the host, and port 443
has to reach the Sumimi process — the challenge is TLS-ALPN-01, so the
handshake itself has to arrive. Behind a reverse proxy that terminates TLS,
use the proxy's own ACME support instead; the [self-hosting guide](../self-host/#option-b-a-reverse-proxy-in-front) has both.

The certificate cache lives in `acme/` inside the instance directory — back it up
with the rest, or the server has to ask for a new one.

## 5. Create the admin account

The server has one user: the administrator. Create it before the first run so
the password is one you chose.

```
sumimi admin --dir ~/sumimi \
  --username admin --password 'a-long-passphrase'
```

If you leave `--password` out, a strong password is generated and printed **once**:

```
$ sumimi admin --dir ~/sumimi --username admin
admin user 'admin' ready
password: 8f3c1b9d0e7a4f26b5c8d1e3a9f7b2c4
(store it now — it is not shown again)
```

> If you skip this
>
> The first `serve` on an empty database creates the admin user anyway, using
> `SUMIMI_ADMIN_USER` (default `admin`) and `SUMIMI_ADMIN_PASSWORD`. If the
> password is unset, one is generated and printed to the log exactly once. It is
> never stored in plaintext.

## 6. The flags

The flags you will use most:

| Flag | Environment variable | Default | Meaning |
| --- | --- | --- | --- |
| `--dir <path>` | `SUMIMI_DIR` | `sumimi` | The instance directory: the events, the accounts, the log, the imports and the cache all live inside it. |
| `--db <path>` | `SUMIMI_DB` | `<dir>/data.duckdb` | Path of the main data file — for keeping the events on a bigger disk than the rest. The events themselves live in `<path>.sites/`, one file per site, beside it. |
| `--backend <name>` | `SUMIMI_BACKEND` | `duckdb` | The data engine: `duckdb` (the default), `sqlite`, `postgres` or `clickhouse`. All four store the same tables and answer the same reports; DuckDB is smaller and faster on the heavy aggregations and it costs more memory (its ingestion is the peak, and a long aggregate grows with the range), SQLite is an ordinary file that many readers can open at once and it stays small, PostgreSQL is the shared one (several instances write into the same database — say where with `SUMIMI_POSTGRES_URL`), ClickHouse is the one for tens of millions of rows (it reads the fastest and takes the least room, and it writes the slowest). **ClickHouse needs 22.11 or newer** — the tables use the column types and the codecs of that era, and an older server is refused with a plain sentence rather than a syntax error. |
| `--host <addr>` | `SUMIMI_HOST` | `0.0.0.0` | Address to bind to. |
| `--port <port>` | `SUMIMI_PORT` | `3000` | Port to listen on. |
| `--jwt-secret <secret>` | `SUMIMI_JWT_SECRET` | generated | Secret used to sign tokens. A random one is generated and stored in the instance directory on first run if unset. |
| `--retention-days <n>` | `SUMIMI_RETENTION_DAYS` | `0` | Default retention window in days. `0` means keep forever. **It applies to every website that does not set its own** — and the deletion rides along with the cold tier's export, so there is no timer of its own. |
| `--region-header <name>` | `SUMIMI_REGION_HEADER` | none | Header carrying the region code, e.g. `CF-IPCountry`. |
| `--js-dir <path>` | `SUMIMI_JS_DIR` | `js` | Directory holding the dashboard frontend files. Only used when `SUMIMI_APP_URL=/app` makes the backend serve the frontend itself. |
| `--docs-dir <path>` | `SUMIMI_DOCS_DIR` | `docs` | Directory holding the documentation site served at `/docs`. |
| `--ssl <domain>` | `SUMIMI_SSL_DOMAIN` | none | Serve HTTPS with a certificate obtained and renewed automatically over ACME. `--ssl-domain` is accepted as an alias. |
| `--ssl-email <address>` | `SUMIMI_SSL_EMAIL` | none | Contact address registered with the ACME provider. Let's Encrypt sends expiry notices there. |
| `--ssl-cache-dir <path>` | `SUMIMI_SSL_CACHE_DIR` | `<instance directory>/acme` | Directory holding the ACME account and the certificates. Back it up. |
| `--ssl-port <port>` | `SUMIMI_SSL_PORT` | `443` | Port used for HTTPS when `--ssl` is set. |

A few more settings have no flag — they are environment-only because they are
per-site policy rather than per-server:

- `SUMIMI_STORE_RAW` — whether to store the visitor's **raw address and raw user agent**. It
  is **off** by default: what is kept is a one-way hash of the two (the
  visitor identifier) and the readings — region, subdivision, city, browser,
  system, device. Set it to `1` to keep the raw address and the raw user agent
  as well; then the visitor identifier can be worked out again from the row,
  which is a privacy trade the site owner makes on purpose.
- `SUMIMI_STORE_BOTS` — whether to store the **crawlers'** hits. It is **on** by default: a
  crawler is kept and **marked** (`bot-ai-…`, `bot-se-…`, `bot-social-…`, `bot-other-unknown`), and the marked
  traffic is left out of the numbers unless the dashboard asks for it. Set it to
  `0` and the crawlers are **dropped at the door**, the way Umami drops
  them: the rows never exist. The trade is the storage (crawlers can outnumber
  the humans a hundredfold) against the ability to ask “how many AI crawlers
  came?” at all — with them dropped, that question has no answer for the past,
  only for what comes after.
- `SUMIMI_KEEP_QUERY` — whether to store the query string of the collected URLs. It is **on**
  by default — **Umami keeps it too**, so an instance that came from Umami
  keeps collecting the same thing and the numbers do not drift after the
  migration. The marketing parameters (UTM) are parsed out of it either way, and
  what is left over is where session tokens and other personal data tend to be.
  Set it to `0` to drop the raw query string (Plausible drops it).
- `SUMIMI_STORE_TITLES` — whether to store the page title. It is **on** by default — the title
  is the site's own content; set it to `0` to leave it out (Plausible does not
  collect it at all).
- `SUMIMI_STORE_REFERRER_PATH` — whether to store the referrer's path (besides its host). It is **on**
  by default; set it to `0` to keep the host alone, which is what the referrer
  breakdown groups by anyway.
- `SUMIMI_STORE_REFERRER_QUERY` — whether to store the referrer's query. It is **on** by default —
  **Umami keeps it too**, so an instance that came from Umami keeps collecting
  the same thing. It is the part of the referrer that can carry a person's data
  (session tokens, search terms), and it is what Plausible drops: set it to `0`
  to drop it.
- `SUMIMI_STORE_CLICK_IDS` — whether to store the ad click ids' *values* (`gclid` and the rest). It is
  **on** by default, **as in Umami**, so that a migration does not change
  what is collected. The value's only use is to tell a paid search from an
  organic one at the moment of collection, and after that it is a person's
  identifier — set it to `0` to drop the values (Plausible keeps only the
  parameter's name).
- `SUMIMI_WARN_DISK_PERCENT` — when the disk the data is on has to be talked about: the percentage of
  free space below which the instance says so. It is **30** by default, and
  the warning comes *while there is still room* — a disk that is full has
  already stopped the instance.
- `SUMIMI_WARN_MEMORY_PERCENT` — when the memory has to be talked about: the percentage of the budget the
  process may hold, above which the instance says so. It is **80** by default.
- `SUMIMI_STORE_COORDINATES` — whether to store the coordinates of the visit. It is **off** by
  default; the region, the subdivision and the city are stored instead, and they
  are what the reports group by.
- `SUMIMI_STORE_WEB_VITALS` — whether to store the web vitals (LCP, INP, CLS, FCP, TTFB). It is
  **off** by default. With it off, the tracker still sends the page view when
  the page is hidden — it just loses the five vitals fields, and the page view
  is recorded without them. The default is off because the vitals are the site's
  own performance, not something every installation needs to keep; set it to `1`
  to store them (Plausible has no such thing).
- `SUMIMI_STORE_SESSION_START` — whether to store the session's start on every row. It is **on** by
  default: it is what the visit's length is measured from.
- `SUMIMI_STORE_LANGUAGE` — whether to store the visitor's language. It is **on** by default (it
  is a dimension the dashboard breaks the traffic down by); Plausible does not
  store it at all.
- `SUMIMI_STORE_SCREEN` — whether to store the screen's resolution (besides the device class). It
  is **on** by default; Plausible stores the device class only.
- `SUMIMI_SESSION_KEY` — where the visitor id's secret comes from: `generated` (the default — the
  instance makes one on first run and keeps it in `session-key` beside the instance), `custom`
  (you bring one: point `SUMIMI_SESSION_KEY_FILE` at it, or set `SUMIMI_SESSION_KEY_VALUE`), or `none` (the old keyless
  derivation — the same identifier on every server, and computable by anybody
  who knows the visitor's address and user agent).
- `SUMIMI_SESSION_KEY_FILE` — a file holding your own key, when `SUMIMI_SESSION_KEY=custom`. A file is the safer form: the
  value does not sit in the environment, where anything on the machine can read
  it.
- `SUMIMI_SESSION_ROTATION` — when the key is replaced: `never` (the default — a visitor's identifier is
  the same across days, and the visitor count of a window is a real count of
  people), or a period such as `day`, `7d` or `30d`. Only a key the instance made can
  be replaced.
- `SUMIMI_SESSION_SCOPE` — the scope a visitor id is derived in, when a site says nothing: `site` (the
  default — the same visitor on two of your sites has two identifiers), `instance` (the
  sites of one instance may be merged), or a word of your own (the sites that
  share it may be merged, wherever they run).
- `SUMIMI_APP_URL` — base URL of the dashboard frontend (`sumimi-app.js` and `sumimi.css`). It defaults to `https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js`, so
  the frontend is served from a CDN out of the box and the backend only ships a
  tiny HTML shell. Set it to `/app` to serve the frontend from the backend's own
  `js/` directory instead — that is what you want on an air-gapped machine, and
  what the container image does. The tracker (`sumimi.js`) is served by the backend
  itself and is unaffected by this setting.

A few more environment variables tune the process rather than the data:

- `SUMIMI_DUCKDB_MEMORY_LIMIT` (default `RAM / 2`) — DuckDB's memory limit, in bytes. A 512 MB box gets 256 MB,
  a 1 GB box gets 512 MB. It is a ceiling, not an allocation: the whole process
  stays under 512 MB on the smallest supported machine, and under 1 GB on a 1 GB
  one — both are asserted by the daily memory-budget job. You can set it
  yourself; the lowest limit we recommend is 128 MB, and how much you need
  depends on how much history you have.
- `SUMIMI_MAX_QUEUE` (default `100000`) — how many events may be buffered in memory before the
  oldest are dropped.
- `SUMIMI_FLUSH_INTERVAL_SECS` (default `2`) — how often the writer commits a batch to disk.
- The settings were called `SUMAMI_*` until v0.2.0. The old names still work — they are
  in people's `.env` files and systemd units — but the new names win when both are
  set. Rename them the next time you touch the file.
- `SUMIMI_UPTIME_INTERVAL_SECS` (default `60`) — how often the uptime of the websites is checked. `0` turns
  the checker off.
- `SUMIMI_UPTIME_TIMEOUT_SECS` (default `10`) — how long a website has to answer before it counts as down.
- `SUMIMI_CACHE_STALE_SECS` (default `30`) — how old a cached report may be. The writer commits every
  couple of seconds, so a cache that only accepted the current version of the
  data would never hit on a busy site; with the window, the numbers on the
  screen are at most that old and the query runs once instead of a hundred
  times. `0` means "only while the data has not changed".
- `SUMIMI_JWT_SECRET_FILE` — path of a file holding the token secret, if you would rather keep it out
  of the environment.
- `MALLOC_MMAP_THRESHOLD_=65536` — not a Sumimi setting, and worth more than all the others together: it
  tells glibc to give the pages of a large freed block back to the operating
  system instead of keeping them, which is **−12% to −21% of the peak** for
  about 5% of the throughput. The container image sets it; on a bare-metal box,
  set it too. It does nothing on macOS.

The `admin` subcommand has its own flags — `--username` (`SUMIMI_ADMIN_USER`, default `admin`), `--password` (`SUMIMI_ADMIN_PASSWORD`) and
`--db` (`SUMIMI_DB`). A third subcommand, `config`, prints the resolved configuration and
exits.

## 7. Create a website

Log in and create the website you want to measure. The website id is what the
tracker needs.

```
# log in
curl -s -X POST http://127.0.0.1:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}'
# {"token":"eyJ...","user":{"id":"...","username":"admin","role":"admin",...}}

# create a website
curl -s -X POST http://127.0.0.1:3000/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}'
# {"id":"3f2a...","websiteId":"3f2a...","name":"My Blog",...}
```

The `domain` field is optional but useful: when set, the tracker can be configured
with the domain instead of the id, and the server can reject hits that arrive
for a website it does not know.

## 8. Install the tracker

The server serves the tracker itself at `/sumimi.js` — it is compiled into the binary,
so it is always available whatever you set `SUMIMI_APP_URL` to. Put this in the `<head>` of
every page you want to measure:

```
<script defer
  src="https://your-sumimi-host/sumimi.js"
  data-website-id="3f2a..."></script>
```

That is the whole integration. A page view is sent automatically on load.
There are more ways to install it — self-hosted, on a CDN, for several sites
at once — and they are all in the [tracker guide](../tracker/).

## 9. Look at the numbers

Open `http://127.0.0.1:3000/` and log in with the admin account. The dashboard is a small HTML
shell that loads the frontend JavaScript. By default that frontend comes from
a CDN (`https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js`), so the backend ships no frontend code; set `SUMIMI_APP_URL=/app` to serve it from
the backend's own `js/` directory instead. The tracker at `/sumimi.js` is always served
by the backend itself.

You can also read the same numbers straight from the database file. The
website id is the full uuid the server gave you — run `sumimi websites` to list the ids of
the sites in your instance:

```
# the ids of the sites in this instance
sumimi websites --db ~/sumimi/data.duckdb

# then read the numbers
sumimi summary --db ~/sumimi/data.duckdb 3f2a1b6c-9d4e-4a71-8f0c-2e5b7d9a1c34
sumimi pages --db ~/sumimi/data.duckdb 3f2a1b6c-9d4e-4a71-8f0c-2e5b7d9a1c34 --limit 10
```

The [CLI reference](../cli/) lists every subcommand and every flag.

## Just want to look at it first?

You do not need a website to see the dashboard working. `sumimi seed` fills a database
with synthetic demo traffic — invented pages, invented visitors, a plausible
traffic shape — so you can evaluate the whole thing without pointing a real
site at it:

```
# the server must be stopped while the database is written
sumimi seed --db ./demo.duckdb --days 30

# then start it on the demo database
sumimi serve --db ./demo.duckdb --port 3000
```

Open `http://127.0.0.1:3000/` and sign in with the admin account (the first start prints its
password once). The seeded website is called "Example Blog". The [CLI reference](../cli/#seed) describes
the flags.

## Next steps

- [Self-host on a cheap VPS](../self-host/) — the service, TLS, the firewall and backups.
- [Tracker options](../tracker/) — custom events, self-hosting, CDN, multiple sites.
- [Privacy and data protection](../privacy/) — what is stored, what is refused, how to erase it.
- [FAQ](../faq/) — common problems and how to solve them.

Sumimi is an independent open-source project, an open-source alternative to
Umami that implements the Umami v2 HTTP API. Apache-2.0 licensed.

---

Sumimi is an independent open-source project, an open-source alternative to Umami that
      implements the Umami v2 HTTP API. Apache-2.0 licensed.
