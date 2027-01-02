---
title: The Sumimi HTTP API — Umami v2 compatible
description: Every Sumimi endpoint: the collection API, the statistics, the websites, the authentication rules, the query parameters and what each metric means.
og_description: Every Sumimi endpoint: the collection API, the statistics, the websites, the authentication rules, the query parameters and what each metric means.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: The Sumimi API is **Umami v2 compatible**: the collection endpoints, the
              authentication flow and the statistics endpoints follow Umami's shape, so existing
              Umami dashboards and trackers work unchanged. Sumimi is an independent open-source project
              that implements the Umami v2 HTTP API; no Umami assets are used.
heading: HTTP API
nav: HTTP API
article: docs-body
---

## Base URL and authentication

All paths are relative to the server root, for example `https://analytics.example.com`.

Statistics and website management require a bearer token:

```
Authorization: Bearer <jwt>
```

The endpoints that are deliberately public — and only these — are `POST /api/send`, `POST /api/collect`,
`GET /api/heartbeat` and `GET /sumimi.js`. Everything else is default-deny: without a valid token you get
`401`.

## Status codes and errors

| Code | Meaning |
| --- | --- |
| `200` | Success. |
| `201` | Created (website creation). |
| `204` | Deleted (website deletion) — no body. |
| `400` | Malformed request. |
| `401` | Missing or invalid token. |
| `404` | No such website or resource. |
| `409` | A website with that domain already exists. |
| `500` | Server error. |

Every error has the same JSON body:

```
{ "error": "invalid username or password", "status": 400 }
```

## Collection

::: endpoint POST /api/send
The Umami v2 collection endpoint. Public, no token required.

```
curl -X POST https://analytics.example.com/api/send \
  -H 'content-type: application/json' \
  -d '{
    "type": "event",
    "website": "3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071",
    "payload": {
      "url": "/posts/hello",
      "hostname": "blog.example.com",
      "title": "Hello",
      "referrer": "https://news.example.com/",
      "language": "en-GB",
      "screen": "1920x1080"
    }
  }'
```

The `type` discriminator decides what the hit is:

| `type` | Meaning |
| --- | --- |
| `event` | A page view when the payload has no `name`; a custom event when it has one. This is how the Umami v2 tracker behaves. |
| `screenview` | A mobile screen view. |
| `identify` | Attaches `data` to the current session. |

The website may be given as a top-level `website` field or inside `payload`; it may be a
website id or a website domain. A payload with a `name` and a `data` object records
a custom event.

The **identity you know the visitor by** goes in the payload as `id` (ours)
or `distinctId` (Umami's) — your own user id, a tenant id, a device id. It is **stored
as it was sent**: it is your own id, not the visitor's — the visitor's side
is hashed instead (the visitor id stays server-derived, and the two are kept
apart).

Responses: `200` on success, `400` for an invalid body or an unknown website.
:::

::: endpoint POST /api/collect
The legacy (Umami v1) collection endpoint: query parameters instead of a JSON
body. Public, no token required. Kept for old trackers.

```
curl -X POST 'https://analytics.example.com/api/collect?type=event&id=3f2a...&url=/posts/hello&title=Hello&hostname=blog.example.com'
```

Accepted parameters:

| Parameter | Meaning |
| --- | --- |
| `id` | The website id. Required. |
| `type` | `event`, `screenview` or `identify`. |
| `url`, `referrer`, `hostname`, `title`, `language`, `screen` | The usual payload fields. |
| `name` | Custom event name. |
| `sessionId` | A client-supplied session id. Only accepted if it looks like an id — letters, digits and `-_.@:/` — never arbitrary user input. |
| `data` | Base64-encoded JSON. Decoded and stored as-is. |
:::

::: endpoint GET /api/heartbeat
Liveness and a few counters. Public, no token required.

```
curl -s https://analytics.example.com/api/heartbeat
```

```
{
  "ok": true,
  "version": "0.25.0",
  "uptimeSeconds": 86400,
  "queued": 12,
  "dropped": 0,
  "websites": 3,
  "duckdbMemoryBytes": 67108864,
  "duckdbMemoryLimit": "128MB",
  "duckdbMemoryLimitEffective": "119.5 MiB",
  "duckdbThreads": 1,
  "flushes": 1042,
  "flushP50Ms": 3,
  "flushP99Ms": 18,
  "flushMaxMs": 141,
  "databaseSizeBytes": 2147483648,
  "inflightRequests": 2,
  "inflightBytes": 268,
  "refusedRate": 0,
  "refusedInflight": 0,
  "refusedBody": 0,
  "admitRps": 20000,
  "rssBytes": 210000000,
  "peakRssBytes": 274000000,
  "machine": {
    "cpu": "Intel(R) Xeon(R) CPU E5-2686 v4 @ 2.30GHz",
    "cores": 1,
    "ramBytes": 536870912,
    "ramLimitBytes": 536870912,
    "os": "linux",
    "arch": "x86_64"
  }
}
```

`queued` is how many events are waiting in the write buffer; `dropped` counts events
discarded because the queue overflowed. A non-zero `dropped` means the server was
overloaded and shed the oldest buffered events — see the [FAQ](../faq/).

The three `refused*` counters say what the admission gate turned away: by rate, by
too many in flight, by a body too large. The memory figures (`duckdbMemoryBytes`, `rssBytes`, `peakRssBytes`)
are what the [memory page](../memory/) talks about.
:::

::: endpoint GET /api/status
The instance's own health — the self-check. How much room is left on the disk
the data is on, how much memory the process is holding against its budget, how
busy the machine is, what the writer is doing, and **what is wrong**, in
words. A token is required.

```
curl -s https://analytics.example.com/api/status \
  -H "Authorization: Bearer $TOKEN"
```

```
{
  "ok": true,
  "disk": { "free": 3310347165696, "total": 7998551654400, "percent": 41 },
  "memory": { "rss": 79364096, "peak": 90177536, "limit": 536870912, "percent": 14 },
  "load": { "one": 2.45, "cores": 16 },
  "writer": { "queued": 0, "dropped": 0, "flushes": 1042, "p99Ms": 18 },
  "websites": 8,
  "warnings": [],
  "thresholds": { "diskPercent": 30, "memoryPercent": 80 }
}
```

The instance samples itself **once a minute** and keeps a week of the
samples, so the numbers above are the ones from the last sample — not a
reading taken while you were waiting for the answer.

**The warnings are said while there is still room.** The disk warns when the
free space falls below `SUMIMI_WARN_DISK_PERCENT` (30% by default) — a disk that is full has already
stopped the instance. The memory warns when the process is holding more than
`SUMIMI_WARN_MEMORY_PERCENT` (80% by default) of the memory it may use.
:::

::: endpoint GET /api/status/samples
The samples of the last minutes — the default is two hours. One row per
minute, with the moment, the load average, the disk, the memory and the
writer's counters.

```
curl -s 'https://analytics.example.com/api/status/samples?minutes=120' \
  -H "Authorization: Bearer $TOKEN"
```
:::

## Authentication

::: endpoint POST /api/login
```
curl -X POST https://analytics.example.com/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}'
```

```
{
  "token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "user": {
    "id": "1b2c3d4e-...",
    "username": "admin",
    "role": "admin",
    "createdAt": "2026-01-15T03:30:00"
  }
}
```

The password is stored as an Argon2id hash and verified in constant time. An
unknown username and a wrong password produce the same message, so the
endpoint does not reveal which usernames exist. Tokens are JWTs signed with
HS256 and are valid for seven days.
:::

::: endpoint POST /api/auth/refresh
Exchange a still-valid token for a fresh one. Send the current token in the
`Authorization` header.

```
curl -X POST https://analytics.example.com/api/auth/refresh \
  -H "authorization: Bearer $TOKEN"
```

Returns the same shape as `/api/login`.
:::

::: endpoint GET /api/me
The authenticated user.

```
curl -s https://analytics.example.com/api/me \
  -H "authorization: Bearer $TOKEN"
```

```
{ "id": "1b2c3d4e-...", "username": "admin", "role": "admin" }
```
:::

## Websites

::: endpoint GET /api/websites
List every website, newest first. Requires a token.

```
curl -s https://analytics.example.com/api/websites \
  -H "authorization: Bearer $TOKEN"
```

```
[
  {
    "id": "3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071",
    "name": "My Blog",
    "domain": "blog.example.com",
    "createdAt": "2026-01-15T03:30:00",
    "updatedAt": "2026-01-15T03:30:00",
    "retentionDays": 365,
    "regionHeader": null,
    "settings": {}
  }
]
```
:::

::: endpoint POST /api/websites
```
curl -X POST https://analytics.example.com/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}'
```

`name` is required and must not be empty. `domain` is optional and must be unique; a
new website inherits the server's default retention window and region-header
setting.

```
201 Created
{
  "id": "3f2a1b4c-...",
  "websiteId": "3f2a1b4c-...",
  "name": "My Blog",
  "domain": "blog.example.com",
  "createdAt": "2026-01-15T03:30:00",
  "updatedAt": "2026-01-15T03:30:00",
  "retentionDays": 365,
  "settings": {}
}
```

`settings` is the site's own set of switches — the per-site overrides of the
instance's defaults. It is always in the response, empty when the site sets
nothing. A switch that is **absent** inherits the instance's default, so
you only name the ones you want to change; `null` means the same as absent. The
switch names are `store_raw`, `store_titles`, `store_referrer_path`, `store_referrer_query`, `keep_query`, `store_click_ids`, `store_coordinates`, `store_web_vitals`, `store_session_start`, `store_language`, `store_screen` and
`session_scope` — a name the server does not know is rejected with `400`.

```
# a site that drops the raw address and the page title
curl -X POST https://analytics.example.com/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","settings":{"store_raw":false,"store_titles":false}}'
```

`409` if a website with that domain already exists.
:::

::: endpoint GET /api/websites/:id
One website, including its data-retention settings.

```
curl -s https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H "authorization: Bearer $TOKEN"
```

Returns the same object shape as the list endpoint.
:::

::: endpoint PUT /api/websites/:id
Update a website. Every field is optional; omitted fields keep their current
value.

```
curl -X PUT https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com","retentionDays":90,"regionHeader":"CF-IPCountry"}'
```

`retentionDays` is `0` for "keep forever". `regionHeader` names the request header that carries the
region code; omit it to keep the current setting. A `null` value does not clear
it — the header stays as it was. `settings` **replaces** the whole switch object:
send `{}` or `null` to put every switch back to the instance's default.
:::

::: endpoint DELETE /api/websites/:id
Delete a website and all of its sessions and events.

```
curl -X DELETE https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H "authorization: Bearer $TOKEN"
```

`204 No Content` on success, `404` if there is no such website.
:::

## Statistics

All statistics endpoints take the same query parameters and return the same
breakdown shape.

### Query parameters

| Parameter | Type | Meaning |
| --- | --- | --- |
| `startAt` | unix milliseconds | Start of the window, inclusive. Defaults to 7 days ago. |
| `endAt` | unix milliseconds | End of the window, exclusive. Defaults to now. |
| `url`, `referrer`, `browser`, `os`, `device`, `region` | string | Dimension filters. An empty value is ignored. |
| `limit` | integer | Maximum rows for breakdown and list endpoints. Default 50, capped at 1000. |
| `offset` | integer | Rows to skip, for pagination. |
| `event` | string | Filter by event name. Accepted by the events breakdown and the events list. |
| `query` | string | Substring filter on the event data. Accepted by the events list only. |
| `markers` | string | The kinds of **marked** traffic to count anyway, comma-separated — `dev`, `test`, `bot-ai`, `bot-se`, `bot-social`, `bot-other`. Marked traffic is **not** part of the numbers by default, so this is how you include it. A group counts all the kinds in it (`bot-ai` covers OpenAI, Anthropic, Perplexity and Apple); a name the server does not know counts nothing. |

Every response carries `x-sumimi-query-ms`: how long the server's own work took, in
milliseconds. It is measured where the work happens, so two engines are
compared by the same ruler — and it is a header, so the shape of the answer
does not change.

Reads only see data that has been committed, which happens every `SUMIMI_FLUSH_INTERVAL_SECS` seconds
(two by default). A page view that was just collected may therefore take a
couple of seconds to show up.

### Metric meanings

pageviews

Total page views.

visitors

Unique visitors, counted with a non-reversible id that is

stable across days

(Umami's

session_id

). "Unique" means unique within the requested window; the same visitor on two
different days is counted once per window they appear in. A visitor whose only
event was a custom event is

not

counted — the rule is Umami's, and it is the same on both sides.

views

The number of sessions (visits). A visit that saw no page view is

not

counted, for the same reason.

bounces

Sessions with exactly one page view.

visitDuration

Average session duration, in seconds.

These definitions live in one place: the server and the [CLI](../cli/) run the same query
code against the same schema, so a metric means exactly the same thing whether
you read it from the API or from the command line. The numbers are equal by
construction, not by convention.

::: endpoint GET /api/websites/:id/stats
The summary metrics, each with the change against the previous window of the
same length.

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../stats?startAt=1767225600000&endAt=1767830400000' \
  -H "authorization: Bearer $TOKEN"
```

```
{
  "pageviews":    { "value": 1523, "change": 12.4 },
  "visitors":     { "value":  842, "change":  8.1 },
  "views":        { "value":  611, "change":  4.9 },
  "bounces":      { "value":  233, "change": -2.3 },
  "visitDuration":{ "value":   84, "change":  1.2 }
}
```
:::

::: endpoint GET /api/websites/:id/stats/metrics
The same metrics as `/stats`, with the period-over-period change reported as zero.
The response shape is identical: every metric is a `{value, change}` object.
:::

::: endpoint GET /api/websites/:id/stats/timeseries
Page views over time, bucketed by hour for windows of two days or less and by
day for longer ones.

```
[
  { "name": "2026-01-15T00:00:00Z", "value": 41, "date": "2026-01-15T00:00:00Z" },
  { "name": "2026-01-15T01:00:00Z", "value": 38, "date": "2026-01-15T01:00:00Z" }
]
```
:::

::: endpoint GET /api/websites/:id/stats/<name>
Each breakdown is a path of its own — there is no wildcard — and they are `pages`,
`referrers`, `browsers`, `os`, `devices`, `regions`, `subdivisions`, `cities`, `languages`, `screens`, `channels`, `hosts`, `events`, `tags`, `query-parameters` and
`urls`. The **channel** is where the visit came from: direct, search,
social, email, paidAds, referral, affiliate, sms, llm, shopping or video. It
is worked out once, when the event is collected, and stored with it — so the
report does not have to guess it from the referrer every time. The **query
parameters** are the ones of the visited pages, counted by name and by
value: `[ { "name": "utm_source", "value": "twitter", "count": 12 } ]`.

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../stats/pages?limit=5' \
  -H "authorization: Bearer $TOKEN"
```

```
[
  { "name": "/posts/hello", "value": 312, "url": "/posts/hello" },
  { "name": "/posts/world", "value": 254, "url": "/posts/world" }
]
```

The `pages` breakdown also returns the URL in a `url` field; the `timeseries` breakdown also
returns the bucket start in a `date` field; the `query-parameters` breakdown returns `name`, `value`
and `count`. The other breakdowns return `name` and `value` only.
:::

::: endpoint GET /api/websites/:id/sessions
The session log, newest first.

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../sessions?limit=2' \
  -H "authorization: Bearer $TOKEN"
```

```
[
  {
    "id": "9f8e7d6c-...",
    "websiteId": "3f2a1b4c-...",
    "createdAt": "2026-01-15T03:30:00",
    "updatedAt": "2026-01-15T03:42:10",
    "hostname": "blog.example.com",
    "channel": "search",
    "url": "/posts/hello",
    "title": "Hello",
    "referrer": "https://news.example.com/",
    "referrerPath": "/articles/one",
    "entryUrl": "/posts/hello",
    "browser": "Chrome",
    "os": "Linux",
    "device": "Desktop",
    "region": "DE",
    "subdivision": null,
    "city": null,
    "language": "en-GB",
    "screen": "1920x1080",
    "views": 3,
    "duration": 730
  }
]
```

A session row holds the *latest* view of a session and is updated in place;
events are append-only. There is no IP address field, because no IP address is
stored. `channel` is where the visit came from (direct, search, social, email, ads)
and `referrerPath` is the path of the referring page — both are only there if the
referrer had one.
:::

::: endpoint GET /api/websites/:id/events
The custom event log, newest first.

```
[
  {
    "id": "c1d2e3f4-...",
    "websiteId": "3f2a1b4c-...",
    "sessionId": "9f8e7d6c-...",
    "createdAt": "2026-01-15T03:35:00",
    "name": "signup",
    "url": "/pricing",
    "hostname": "blog.example.com",
    "data": "{\"plan\":\"free\"}"
  }
]
```

`data` is the free-form object you sent. It is stored exactly as supplied, so it
must not contain personal data.
:::

## The control plane

Everything an instance keeps that is *not* analytics: the log, the Search
Console import, the saved reports, the assistant's conversations, the teams
and the report cache. These live in the instance store — a small database of
their own — so they survive an analytics rebuild.

::: endpoint GET /api/logs
What happened in this instance, newest first.

```
curl -H "authorization: Bearer $TOKEN" \
  'http://127.0.0.1:3000/api/logs?kind=import&limit=20'
```

```
[
  {
    "at": "2026-03-01T12:00:00",
    "level": "info",
    "kind": "import",
    "actor": null,
    "websiteId": "3f2a1b4c-...",
    "message": "imported 500 Search Console rows",
    "data": null
  }
]
```
:::

::: endpoint POST /api/gsc/import
Import a Search Console export. **All or nothing**: the whole file lands in
one transaction, so a dump that fails halfway does not leave half a week of
rows behind.

```
curl -X POST http://127.0.0.1:3000/api/gsc/import \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{
    "website": "3f2a1b4c-...",
    "source": "gsc.csv",
    "rows": [
      { "date": "2026-03-01", "query": "sumimi", "page": "https://example.com/",
        "clicks": 42, "impressions": 3100, "ctr": 0.0135, "position": 3.2 }
    ]
  }'
```

```
{ "id": 1, "rows": 1, "at": "2026-03-02T09:00:00" }
```

The command line does the same thing, and reads the CSV file itself: `sumimi gsc import gsc.csv --website <id>`.
:::

::: endpoint GET /api/websites/:id/gsc
The imported rows, newest day first.

```
[
  {
    "date": "2026-03-01",
    "query": "sumimi",
    "page": "https://example.com/",
    "clicks": 42,
    "impressions": 3100,
    "ctr": 0.0135,
    "position": 3.2
  }
]
```
:::

::: endpoint GET /api/websites/:id/gsc/imports
What was imported, and when.

```
[{ "id": 1, "rows": 500, "at": "2026-03-02T09:00:00" }]
```
:::

::: endpoint POST /api/snapshots
Save a report under a name. The report is run *now*, and both the question and
the answer are stored — so a saved report is a saved **question**, not a
saved number.

```
curl -X POST http://127.0.0.1:3000/api/snapshots \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{
    "name": "monday",
    "spec": { "website": "3f2a1b4c-...", "report": "summary",
              "startAt": 1772323200000, "endAt": 1772409600000 }
  }'
```

`report` is one of the eighteen reports — `summary`, `timeseries`, `pages`, `referrers`, `browsers`, `os`, `devices`, `regions`,
`subdivisions`, `cities`, `languages`, `screens`, `channels`, `hosts`, `events`, `tags`, `queryParameters` or `sessions`. The full list is
what the breakdown endpoints take.
:::

::: endpoint POST /api/snapshots/:name/run
Run a saved report again: the stored question is asked against the data *as it
is now*, and the answer replaces the old one.
:::

::: endpoint DELETE /api/snapshots/:name
Forget a saved report. `204` when it was there, `404` when it was not.
:::

::: endpoint POST /api/chat/sessions
The assistant's conversations. `GET` lists them, `POST` starts one; `GET /api/chat/sessions/:id` returns its
messages, oldest first, and `POST /api/chat/sessions/:id/messages` adds one.
:::

::: endpoint POST /api/chat/sessions/:id/ask
Ask a question, get an answer. The question is turned into a report — the same
report the dashboard asks for — the report is run, and the answer is written
from the numbers that came back. The answer never contradicts the dashboard
and never invents a number, so it needs no API key: nothing leaves the box.

```
curl -X POST http://127.0.0.1:3000/api/chat/sessions/9f1c.../ask \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "question": "why did traffic drop last week?" }'
```

```
{
  "message": {
    "id": 12,
    "role": "assistant",
    "content": "Over the last 7 days: 1,204 page views. That is -12.4% against the previous 7 days. The biggest movers: /pricing (-180), /docs (-60).",
    "data": "{ ... the numbers the answer was made of ... }"
  },
  "facts": { "metric": "pageviews", "summary": { ... }, "movers": [ ... ] },
  "report": "summary"
}
```

The questions it understands are the ones a site owner asks: how many visitors
or page views, over which window (`last 30 days`, `this week`, `最近 30 天`), broken down by pages,
referrers, browsers, devices or regions, and compared with the period before.
Questions in Chinese are answered in Chinese.
:::

::: endpoint POST /api/websites/:id/ask
The same assistant, without the conversation: one question, one answer,
nothing written down. It is what the MCP server calls.

```
curl -X POST http://127.0.0.1:3000/api/websites/3f2a.../ask \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "question": "how many visitors in the last 30 days?" }'
```

```
{
  "text": "Over the last 30 days: 1,204 visitors.",
  "facts": { "metric": "visitors", "summary": { ... } },
  "report": "summary"
}
```

The website may be named by its id or by its domain.
:::

::: endpoint POST /api/teams
The teams of this instance. `GET` lists them, `POST` creates one; `GET /api/teams/:id` returns one
and `DELETE` removes it along with its memberships.

```
curl -X POST http://127.0.0.1:3000/api/teams \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "name": "Marketing" }'
```
:::

::: endpoint POST /api/teams/:id/members
The members of a team. `GET` lists them, `POST` adds one or changes their role, and
`DELETE /api/teams/:id/members/:username` removes one. The role is `owner`, `member` or `viewer`.

The **team** role lives in the membership; the account keeps its
**instance** role. Putting an account in a team never takes its instance
rights away, and taking it out never gives it any back.

```
curl -X POST http://127.0.0.1:3000/api/teams/7a2e.../members \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "username": "alice", "role": "viewer" }'
```
:::

::: endpoint DELETE /api/cache
The report cache. `GET` says how many answers it holds, `DELETE` empties it.

The cache carries the version of the data it was computed from and the moment
it was computed. While the version still matches, the answer is exactly right.
After a write the answer may still be used for as long as the stale window
allows — `SUMIMI_CACHE_STALE_SECS`, 30 seconds by default, `0` for "only while the data has not
changed". The window is what makes the cache worth having: the writer commits
every couple of seconds, so a cache that only accepted the current version
would never hit on a busy site.
:::

::: endpoint GET /api/uptime/targets
The **targets** — the servers this instance watches. The uptime is its own
kind of thing: what is watched is an address, and a website is only one of the
things that can be watched.

`POST` adds one. The body takes `url` — the address that is asked — and `name`, the
name a reader knows it by. `monitorType` is the kind of probe (`http`, `tcp`, `ping`), and `intervalSecs`,
`timeoutSecs`, `maxRetries` and `retryIntervalSecs` are Kuma's knobs. `orgId` puts the target into one of your
orgs.

```
curl -X POST http://127.0.0.1:3000/api/uptime/targets \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "name": "My server", "url": "https://example.com/health" }'
```
:::

::: endpoint GET /api/uptime/targets/:id
One target. `PATCH` changes it, `DELETE` stops watching it.
:::

::: endpoint POST /api/uptime/targets/:id/check
Check the target **now** and record the answer. A failed check also asks two
references (`bing.com` and `8.8.8.8:53`), so "the server is down" and "this machine has no
internet" are never confused.

```
curl -X POST http://127.0.0.1:3000/api/uptime/targets/9f1c.../check \
  -H "authorization: Bearer $TOKEN"'
```
:::

::: endpoint GET /api/uptime/events
The **changes** — the table the reader watches. `limit` says how many: 25 by
default, 500 at the most.
:::

## Static files

| Path | What it serves |
| --- | --- |
| `GET /` | The dashboard shell — a small HTML document that loads the frontend JavaScript. |
| `GET /sumimi.js` | The tracker. |
| `GET /app/{path}` | The dashboard frontend files, from `SUMIMI_JS_DIR`. |
| `GET /docs` | This documentation site, from `SUMIMI_DOCS_DIR`. |
| `GET /docs/{path}` | The individual pages of the documentation site. |

## A complete example

Log in, create a website, send a hit and read the statistics back — end to
end:

```
# 1. log in
TOKEN=$(curl -s -X POST http://127.0.0.1:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}' \
  | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')

# 2. create a website
SITE=$(curl -s -X POST http://127.0.0.1:3000/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}' \
  | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')

# 3. send a page view
curl -s -X POST http://127.0.0.1:3000/api/send \
  -H 'content-type: application/json' \
  -d "{\"type\":\"event\",\"website\":\"$SITE\",\"payload\":{\"url\":\"/hello\"}}"

# 4. read the numbers
sleep 3
curl -s "http://127.0.0.1:3000/api/websites/$SITE/stats" \
  -H "authorization: Bearer $TOKEN"
```

Sumimi is an independent open-source project, an open-source alternative to
Umami that implements the Umami v2 HTTP API. Apache-2.0 licensed.

---

Sumimi is an independent open-source project, an open-source alternative to Umami that
      implements the Umami v2 HTTP API. Apache-2.0 licensed.
