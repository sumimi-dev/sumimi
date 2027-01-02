---
title: The Sumimi CLI — analyse the data offline
description: The sumimi command line: read a DuckDB file directly or talk to a running server, export reports, back up, prune, and run the MCP server.
og_description: The sumimi command line: read a DuckDB file directly or talk to a running server, export reports, back up, prune, and run the MCP server.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: `sumimi` is one self-contained executable with DuckDB compiled in — no shared
              library to install alongside it. The same program is the server
              (`sumimi serve …`) and the analyser (`sumimi summary …`); this
              page is about the analyser half. It answers the same questions whether it reads a
              `.duckdb` file directly or talks to a running server over HTTP — so the same
              command works on your laptop with the file copied over, and on the box itself.
heading: The `sumimi` CLI
nav: CLI
article: docs-body
---

## One binary, two modes

There is only one file to download. The release archive also ships `sumimi-server` and `sumimi-client`
as **symlinks** to `sumimi`, for people who prefer the explicit name; the program
switches mode by the name it was invoked under. `sumimi-server serve` and `sumimi-client summary` therefore both
work, but they are the same executable.

| I want to… | Command |
| --- | --- |
| Run the server | `sumimi serve --db ./sumimi/data.duckdb --port 3000` |
| Manage the admin account | `sumimi admin --username admin` |
| Print the resolved configuration | `sumimi config` |
| Analyse a database | `sumimi summary <website-id> --from 7d` |
| Break the traffic down | `sumimi pages`, `sumimi referrers`, `sumimi browsers`, `sumimi os`, `sumimi devices`, `sumimi regions`, `sumimi subdivisions`, `sumimi cities`, `sumimi languages`, `sumimi screens`, `sumimi channels`, `sumimi hosts`, `sumimi tags`, `sumimi query-parameters` |
| Look at the raw records | `sumimi events`, `sumimi sessions`, `sumimi timeseries` |
| Export a report | `sumimi export <website-id> pages --format csv` |
| Fill a database with demo traffic | `sumimi seed --db ./sumimi/data.duckdb` |
| Enforce retention / delete a site | `sumimi prune`, `sumimi erase` |
| Give the dead space back | `sumimi compact` |
| Import Search Console rows | `sumimi gsc import gsc.csv --website <id>`, `sumimi gsc list --website <id>` |
| Store the credentials for a server | `sumimi login <url>` |
| Bring another system's data in | `sumimi migrate umami --pg postgresql://…`, `sumimi migrate plausible --clickhouse http://… --pg postgresql://…` |
| Install a corpus of Parquet files | `sumimi import --dir <directory>` |

The `serve`, `admin` and `config` subcommands belong to the server half and are described
in the [install guide](../install/) and the [self-hosting guide](../self-host/). Everything else on this page is the analyser.

## Two sources, one interface

Pick exactly one source. Most subcommands work in both modes.

| Mode | Flags | Notes |
| --- | --- | --- |
| Local file | `--db <path>` (default `<dir>/data.duckdb`) | The file is opened read-only. `prune`, `erase`, `compact` and `seed` open it read-write. |
| HTTP API | `--url http://host:3000` plus `--username`/`--password` or `--token` | Logs in as the admin account via `POST /api/login` and caches the token in `~/.config/sumimi/credentials.json` (mode `0600`). |

Six subcommands are local-only, because they touch the database file itself
rather than the data in it: `seed` (writes demo traffic), `prune` (enforces the
retention window), `erase` (deletes a website), `compact` (copies the files and swaps
them in), `migrate` (reads another system's database and writes the rows into this
instance's cold tier) and `import` (installs a corpus into this instance's cold
tier).

```
# read a database file
sumimi summary --db /var/lib/sumimi/sumimi.duckdb 3f2a...

# or talk to a running server
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a...

# with a token you already have
sumimi summary --url http://127.0.0.1:3000 --token eyJhbGciOi... 3f2a...
```

In HTTP mode the command asks the server for the numbers; in local mode it
runs the *same* queries against the file directly. They are the same query
code, so the numbers agree.

## Common flags

| Flag | Meaning |
| --- | --- |
| `--db <path>` | The database file to read (local mode). Default `<dir>/data.duckdb` — with the default `--dir`, that is `sumimi/data.duckdb`. The events live in `<path>.sites/`, one file per site, and are found beside it. |
| `--dir <path>` | The instance directory: the accounts, the log, the imports and the cache live in it. Default `sumimi`. |
| `--backend <name>` | The data engine: `duckdb` (the default), `sqlite`, `postgres` or `clickhouse`. All four hold the same tables and answer the same reports. With `postgres` and `clickhouse` the database is not a file — it is named by `SUMIMI_POSTGRES_URL` and `SUMIMI_CLICKHOUSE_URL`. |
| `--url <url>` | Base URL of a running server (HTTP mode). |
| `--token <token>` | Bearer token for HTTP mode. Bypasses the credential cache. |
| `--username <name>` | Admin username for HTTP mode. |
| `--password <pass>` | Admin password for HTTP mode. |
| `--json` | Machine-readable output instead of a table. |
| `--from <date>` | Start of the window. A relative range (`7d`, `24h`, `30m`), a date (`2026-01-01`), a timestamp (`2026-01-01T10:00:00`) or an RFC 3339 timestamp (`2026-01-01T10:00:00Z`). |
| `--to <date>` | End of the window. Same format as `--from`. |
| `--limit <n>` | How many rows to show, on the row-based reports. Default 50. |

The website id is a positional argument, not a flag: `sumimi pages 3f2a...`. `--from`, `--to` and `--limit`
come after it. `summary` takes the website id and the window but no `--limit`; `websites` takes
no arguments at all.

The source flags have environment equivalents: `SUMIMI_DB`, `SUMIMI_URL`, `SUMIMI_TOKEN`, `SUMIMI_ADMIN_USER`, `SUMIMI_ADMIN_PASSWORD`, `SUMIMI_DIR`
and `SUMIMI_BACKEND`.

## Commands

### `websites`

List the websites of the instance — from a database file or from a running
server.

```
sumimi websites --db /var/lib/sumimi/sumimi.duckdb
sumimi websites --url http://127.0.0.1:3000 --username admin --password '...'
```

```
ID                                    NAME          DOMAIN       CREATED
------------------------------------  ------------  -----------  --------------------------
3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071  My Blog       blog.example.com  2026-01-12
7c8d9e0f-1a2b-3c4d-5e6f-708192a3b4c5  My Shop       shop.example.com  2026-02-03
```

### `summary`

The headline numbers for a window: page views, visitors, visits, bounces and
average visit duration.

```
sumimi summary --db ./sumimi/data.duckdb 3f2a... --from 7d
```

```
METRIC              VALUE
------------------  -----
Pageviews           1523
Visitors            842
Views                611
Bounces              233
Visit duration (s)    84
```

### `pages`

The most visited paths.

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --limit 5
```

```
NAME                                VALUE
----------------------------------  -----
/posts/hello                          312
/posts/world                          254
/pricing                               98
```

### `referrers`

Where the traffic came from.

```
sumimi referrers --db ./sumimi/data.duckdb 3f2a...
```

```
NAME                             VALUE
-------------------------------  -----
(direct)                         223
https://www.google.com/          213
https://duckduckgo.com/          104
```

Visits with no referrer are counted as `(direct)` rather than `unknown`.

### `browsers`

The browser breakdown. The operating system, device, region, language and
screen breakdowns each have their own subcommand: `os`, `devices`, `regions`, `languages` and `screens`.
They take the same arguments and print the same shape of table.

```
sumimi browsers  --db ./sumimi/data.duckdb 3f2a...
sumimi os       --db ./sumimi/data.duckdb 3f2a...
sumimi devices  --db ./sumimi/data.duckdb 3f2a...
sumimi regions --db ./sumimi/data.duckdb 3f2a...
```

### `events`

The custom events, grouped by name and counted — the same breakdown the `/stats/events`
endpoint returns.

```
sumimi events --db ./sumimi/data.duckdb 3f2a...
```

```
NAME                  VALUE
--------------------  -----
newsletter_subscribe  34
signup                23
download              8
```

To read the individual event records — with their properties — use the API's
`/api/websites/:id/events` endpoint, which returns the raw log rather than the breakdown.

### `sessions`

The session log, newest first.

```
sumimi sessions --db ./sumimi/data.duckdb 3f2a... --limit 3
```

### `timeseries`

Page views over time, hourly or daily depending on the window.

```
sumimi timeseries --db ./sumimi/data.duckdb 3f2a... --from 30d
```

```
DATE                  VIEWS
--------------------  -----
2026-10-25T00:00:00Z    31
2026-10-26T00:00:00Z    68
2026-10-27T00:00:00Z   102
```

### `export`

Export the data of one website as JSON or CSV.

```
sumimi export --db ./sumimi/data.duckdb 3f2a... pages --format csv > traffic.csv
sumimi export --db ./sumimi/data.duckdb 3f2a... summary --format json > traffic.json
```

The report comes after the website id and names what to export: `summary`, `pages`, `referrers`,
`browsers`, `events`, `sessions` or `timeseries`. The format is `json` (the default) or `csv`.

Write the output to a file rather than to the terminal when you are exporting
a large window; the table format is for reading, the export format is for
feeding into something else.

> Custom event properties
>
> Custom event properties are free-form data that you supplied when tracking.
> The CLI prints them verbatim, and an export writes them to a file. If they
> contain personal data, that is personal data in your database — see the
> [privacy page](../privacy/).

### `seed`

Fill a database with **synthetic** demo traffic, so you can look at the
dashboard — or a demo of it — without pointing a real site at it. The data is
entirely invented: invented domains, invented visitors, an invented traffic
shape.

```
sumimi seed --db ./sumimi/data.duckdb --days 30 --visitors 140 \
  --website "Example Blog" --domain example.com
```

```
seeded 3992 page views and 724 events
seed: 11935966404845305857
as of: 2026-01-15T00:00:00
website: e00f7a9b-ab5c-46ac-8293-f28541b85172
start the server and open the dashboard to see it
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--db <path>` | `<dir>/data.duckdb` | The database file to write to. Created if it does not exist. |
| `--days <n>` | `30` | How many days of history to generate. |
| `--visitors <n>` | `120` | Roughly how many visitors per day. |
| `--website <name>` | `Example Blog` | The name of the website to seed. It is created when missing. |
| `--domain <domain>` | `example.com` | The domain of the seeded website. |
| `--seed <n>` | `11935966404845305857` | The seed of the generator. The same seed and the same as-of give the same rows. |
| `--as-of <moment>` | the moment the seed runs | When the generated history is as of: `YYYY-MM-DD` (midnight UTC) or an RFC 3339 time. Pin it and the same seed gives the same rows every time. |
| `--replace` | off | Whether the site's old rows are deleted before the new ones go in. |

The generated traffic is not uniform noise: pages, referrers, regions and
browsers follow weighted distributions, some visitors come back during the
same day, weekends dip below weekdays, and a handful of custom events are
recorded along the way.

> Stop the server first
>
> `seed` writes directly to the database file, and DuckDB allows only one writer
> per file. Stop the server before seeding it, and start it again afterwards.

### `geoip download`

Download the **geolocation database**, so the server can work out where a
visitor is: the region, the subdivision, the city and the coordinates.

```
sumimi geoip download
```

```
[sumimi] wrote ./sumimi/geoip/DBIP-Lite.mmdb (60.2 MB)
[sumimi] the download was 12.4 MB
[sumimi] the server holds the file in memory: about 60.2 MB
[sumimi] the geolocation is ready — restart the server to use it
[sumimi] Geolocation data by DB-IP (https://db-ip.com), under the Creative Commons BY 4.0 licence.
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--region` | off | The small database: the region only. It lands as `DBIP-Lite-Country.mmdb` and is about a tenth of the size — it is what a small box can hold in memory. |
| `--dir <path>` | `sumimi` | The instance directory. The database lands in `<path>/geoip/`. |

The database is **DB-IP Lite**, in the **mmdb format** — the same format
MaxMind uses. It is not shipped with Sumimi: it is tens of megabytes and it
goes out of date every month, so downloading it is the site owner's job.

Expect about **60 MB** for the city database (`DBIP-Lite.mmdb`) and about **4 MB** for
the region one (`DBIP-Lite-Country.mmdb`). The command prints the size it wrote and the size it
downloaded; the download is compressed and the file on disk is not.

The server reads it at startup, from the instance directory. **Without it,
nothing is looked up** — the region then comes from the edge header (`CF-IPCountry` and
friends), exactly as before. Restart the server after the download.

> The attribution is not optional
>
> DB-IP Lite is under the Creative Commons BY 4.0 licence: free to use, as long
> as DB-IP is credited. The command prints the credit; keep it wherever you show
> the reports.

### `prune`

Enforce the retention window: delete sessions and events older than the
configured number of days. `0` days means keep everything, so nothing is
deleted.

```
# local file — opened read-write for this command only
sumimi prune --db /var/lib/sumimi/sumimi.duckdb 3f2a...
```

This one is local-only: the server has no pruning endpoint yet, so `prune` works
on the database file and nowhere else. Stop the service, prune the file, start
the service again — never point the CLI at a database file the server
currently has open.

### `erase`

Delete a website and all of its data. This is the "right to be forgotten"
button: `erase` removes the website, its sessions and its events.

```
sumimi erase --db /var/lib/sumimi/sumimi.duckdb 3f2a...
```

It asks for confirmation unless `--yes` is given. Like `prune`, this is local-only. To
erase a website while the server is running, call `DELETE /api/websites/:id` against the API instead.

### `compact`

Give the dead space back. The files are copied and swapped in: the tables are
written into a new file, and the new file takes the place of the old one when
the copy is done. DuckDB never returns the blocks a delete or an update frees,
so a file that has been written and rewritten keeps them.

```
# every file of the instance
sumimi compact --db /var/lib/sumimi/sumimi.duckdb

# just one website's file
sumimi compact --db /var/lib/sumimi/sumimi.duckdb 3f2a...

# even when there is little to gain
sumimi compact --db /var/lib/sumimi/sumimi.duckdb --force
```

Less than a megabyte of dead space, and less than a twentieth of the file,
means there is nothing worth the copy — because the copy reads the whole file
and writes it again. `--force` does it anyway. The command prints the size before
and after, and how much was given back.

Like `prune` and `erase`, this one is local-only, and it is **DuckDB-only**: with
another backend it stops with an error, because the dead space is DuckDB's.
The server has to be stopped while it runs — a rename under an open handle
would leave the server reading the old file.

### `gsc import`, `gsc list`

The Google Search Console import: `sumimi gsc import` reads an export from the Search Console
and writes its rows into a website, and `sumimi gsc list` shows what was imported. The
export is a CSV file, and the website is required — `--website` takes the website id.

```
sumimi gsc import gsc.csv --website 3f2a...
sumimi gsc list --website 3f2a...
```

`gsc list` shows 20 rows by default; `--limit` changes that.

### `migrate umami`, `migrate plausible`

Bring another system's data into this instance. The rows land in the **cold
tier**, as standard Iceberg tables, so the reports read them and any Iceberg
reader reads them too. Nothing is downloaded and nothing else is installed:
the product's own engine asks the source database directly.

```
# Umami's PostgreSQL
sumimi migrate umami --pg postgresql://user:password@host/dbname

# Plausible's ClickHouse (and its PostgreSQL, for the sites)
sumimi migrate plausible --clickhouse http://host:8123 \
  --pg postgresql://user:password@host/dbname
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--pg <url>` | **required** | The PostgreSQL URL. It has to be reachable from this machine. For `migrate plausible` it holds the sites. |
| `--clickhouse <url>` | `http://localhost:8123` | ClickHouse's HTTP interface. Only for `migrate plausible`. |
| `--database <name>` | `plausible_events` | The database the events live in. Only for `migrate plausible`. |
| `--user <name>` | none | ClickHouse's user. Only for `migrate plausible`. |
| `--password <pass>` | none | ClickHouse's password. Only for `migrate plausible`. |

This one is local-only: it writes into the instance's own DuckDB file, so `--url`
does not apply to it.

### `import`

Install a corpus — a directory with one sub-directory per site, each holding a
Parquet file — into this instance. The rows land in the **cold tier**, as
standard Iceberg tables, the same place `migrate` puts them, so the reports read
them and any Iceberg reader reads them too. Nothing is compiled and nothing is
downloaded: the corpus is the data, and this command is the installer.

```
sumimi import --dir ~/corpus/v1 --instance ./sumimi
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--dir <directory>` | **required** | The corpus: one directory per site, each holding a `website_event.parquet`, with a `manifest.json` beside them. The directory's name is the site's id. |
| `--instance <directory>` | `sumimi` | The instance the rows go into — the one the server reads. |

A file whose rows carry another site's id is refused at the import, not in a
report.

### `channels`, `subdivisions`, `cities`, `hosts`, `tags`

The other breakdowns: the traffic channel (direct, Search, Social, email,
paidAds, referral, affiliate, sms, llm, Shopping, Video), the subdivision and
the city of the visitor, the hostname of the site and the tag of a custom
event. They take the same arguments as the other reports.

```
sumimi channels --db ./sumimi/data.duckdb 3f2a...
sumimi subdivisions  --db ./sumimi/data.duckdb 3f2a...
sumimi cities   --db ./sumimi/data.duckdb 3f2a...
sumimi hosts    --db ./sumimi/data.duckdb 3f2a...
sumimi tags     --db ./sumimi/data.duckdb 3f2a...
```

`sumimi query-parameters` shows the query parameters of the visited pages, counted by name and by
value.

```
sumimi query-parameters --db ./sumimi/data.duckdb 3f2a...
```

### `uptime`

Check whether a website is up. When the site does not answer, two references
are asked as well — `bing.com` and `8.8.8.8:53` — so "the site is down" and "this machine has
no internet" are not confused.

```
# is it up?
sumimi uptime https://example.com

# watch more endpoints of a website
sumimi uptime --website 3f2a... --add https://example.com/health
sumimi uptime --website 3f2a... --list
sumimi uptime --website 3f2a... --remove https://example.com/health

# check every endpoint of a website now
sumimi uptime --website 3f2a... --check-all
```

The checks are recorded in the instance store (or sent to the API when `--url` is
used). A failed check says whether the network was the problem.

### `service`

Run the server as a service — **no systemd, no root, no init script**. The
server runs under a supervisor: a second process that owns it and restarts it
when it dies. Everything lives inside the instance directory, so the service
runs as the user who installed it.

```
# start it, with a domain: the certificate is issued for it
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com

# what is it doing?
sumimi service status --dir ~/sumimi

# stop it — the writer flushes and the instance store is checkpointed
sumimi service stop --dir ~/sumimi

# stop it and start it again, with the same arguments
sumimi service restart --dir ~/sumimi
```

The flags of `start` are the server's own: `--domain`, `--email`, `--port`, `--host` and `--ssl-port`, alongside
the global `--dir`, `--db` and `--backend`. The server's output goes to `<dir>/service/log`.

```
$ sumimi service status --dir ~/sumimi
state:     running
pid:       41553 (supervisor)
server:    41572
uptime:    3602s
restarts:  0
port:      3000
dashboard: https://stats.example.com/
instance:  /home/you/sumimi
log:       /home/you/sumimi/service/log
```

If the server keeps dying, the supervisor says so in `restarts`, and gives up after
five failures in a row rather than restarting a broken thing forever. The [self-hosting guide](../self-host/)
has the whole deployment.

### `ping`

Ask a server for its heartbeat. The exit code is the answer: zero when it
answered, one when it did not. This is the health check of a container.

```
$ sumimi ping --url http://127.0.0.1:3000
http://127.0.0.1:3000 is up (version 0.25.0)
```

## The MCP server

`sumimi mcp` speaks the [Model Context Protocol](https://modelcontextprotocol.io): JSON-RPC 2.0 over stdio, the way an MCP client expects. It
offers the analytics as **three tools** — the numbers, a question, and a way
to record an event:

| tool | what it does |
| --- | --- |
| `sumimi_report` | Run a report — the summary, the top pages, the traffic sources, the breakdowns, the sessions, the time series — and get the numbers as JSON. |
| `sumimi_record` | Record a page view or a custom event, through the same endpoint the tracker posts to. |
| `sumimi_ask` | Ask a question in plain language and get the answer computed from the database. |

```
# against a running server
sumimi mcp --url http://127.0.0.1:3000 --token '...'

# against a local database (read-only when a server holds it)
sumimi mcp --db ./sumimi/data.duckdb

# register it with a client
claude mcp add sumimi -- sumimi mcp --url http://127.0.0.1:3000 --token '...'
```

There are **no tools that change anything**: nothing creates a website,
changes a setting, prunes data or erases anything. The server can look, count
and record a page view or a custom event — and nothing else. Every number it
returns comes from the same reports the dashboard runs, so the agent and the
owner cannot see different numbers.

## JSON output

Every command accepts `--json`, which is what you want in a script:

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --json | jq '.[0].url'
```

```
[
  {
    "name": "/posts/hello",
    "url": "/posts/hello",
    "value": 312
  },
  {
    "name": "/posts/world",
    "url": "/posts/world",
    "value": 254
  }
]
```

## Credentials

In HTTP mode, when you give `--username` and `--password`, the token is cached in `~/.config/sumimi/credentials.json` with mode
`0600`, so later commands can be run without repeating the password. Pass `--token` to
bypass the cache entirely.

```
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a...
sumimi summary --url http://127.0.0.1:3000 3f2a...   # uses the cached token
```

The `login` subcommand does the same thing up front: it checks the credentials
against the server and stores them.

```
sumimi login http://127.0.0.1:3000 --username admin
# the password is asked for interactively when --password is omitted
credentials saved to /home/you/.config/sumimi/credentials.json
logged in to http://127.0.0.1:3000
```

## Safety rules

- The CLI opens a local database **read-only**, except for `prune`, `erase`, `compact` and
  `seed`.
- It never writes to a database the server currently has open.
- Destructive operations work on the database file, so they need the server to
  be stopped. To delete a website while the server is running, use the API
  (`DELETE /api/websites/:id`), which is subject to the same authorisation as everything else.
- Output is truncated to `--limit` rows (default 50, capped at 1000) so a stray
  command cannot flood your terminal. `export` ignores `--limit` and asks for up to 10000
  rows.

## Examples

### Yesterday's top pages

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --from 2026-01-14 --to 2026-01-15
```

### A weekly report as CSV

```
sumimi export --db ./sumimi/data.duckdb 3f2a... pages --format csv --from 30d > last-30-days.csv
```

### Counting unique visitors per day

```
sumimi timeseries --db ./sumimi/data.duckdb 3f2a... --from 7d --json | jq 'map(.value)'
```

### Auditing a running server

```
sumimi websites --url http://127.0.0.1:3000 --username admin --password '...'
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a... --from 30d
```

### A demo database to look at

```
# the server must be stopped while the database is written
sumimi seed --db ./demo.duckdb --days 30
sumimi serve --db ./demo.duckdb --port 3000
```

The `sumimi` CLI is original work, Apache-2.0 licensed together with the rest of
Sumimi. All licences are recorded in `assets/CREDITS.md`.

---

The `sumimi` CLI is original work, Apache-2.0 licensed together with the rest
      of Sumimi. All licences are recorded in `assets/CREDITS.md`.
