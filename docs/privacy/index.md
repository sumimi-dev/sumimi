---
title: Privacy and data protection — Sumimi
description: Exactly what Sumimi collects, what it refuses to collect, how the visitor identifier works, how to erase the data, and what the server never sends anywhere.
og_description: Exactly what Sumimi collects, what it refuses to collect, how the visitor identifier works, how to erase the data, and what the server never sends anywhere.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: Analytics software handles data that identifies people. The rules on this page are not
              stylistic preferences — they are acceptance criteria in Sumimi's own design, and a
              feature that would violate them is out of scope. Read them before you deploy, and read
              them again before you add custom events.
heading: Privacy and data protection
nav: Privacy
article: docs-body
---

> The short version
>
> No cookies. No `localStorage`. No fingerprinting. The visitor's IP address and
> user agent are **not** stored — what is kept is a one-way hash of the two, and
> that hash *is* the visitor's identifier; what else is kept are the readings
> (region, city, browser, system, device). Set `SUMIMI_STORE_RAW=1` to keep the
> raw address and the raw user agent as well. Query strings are **kept** by
> default — the marketing parameters are parsed out of them either way — so set
> `SUMIMI_KEEP_QUERY=0` to drop the raw query string itself. Do Not Track and
> Global Privacy Control are sent by default; put `data-do-not-track="true"` on
> the script to honour them. Geography recorded only if you configure an edge
> header or download a geolocation database. The service makes no outbound call
> that carries your data away — only the uptime checks you asked for, and the
> certificate if you turned `--ssl` on. Retention is a setting you control.

## What is collected

Everything Sumimi records is listed here. Everything not on this list is not
recorded. All of it is optional, and all of it is coarse.

| Data | Where it comes from | Notes |
| --- | --- | --- |
| Page URL | The tracker | The path. The query string is parsed — the marketing parameters come out of it — and the raw string is kept by default. Set `SUMIMI_KEEP_QUERY=0` to drop it. |
| Referrer | The tracker | The host and the path. The query is kept by default. Set `SUMIMI_STORE_REFERRER_QUERY=0` to drop it. |
| Page title | The tracker | The `<title>` of the page. It is the site's own content, so it is kept; set `SUMIMI_STORE_TITLES=0` to leave it out. |
| Host name | The tracker | The visitor's host, e.g. `blog.example.com`. |
| Browser family and version | The `User-Agent` header | Parsed **server-side**. No browser-side feature detection. |
| OS family and version | The `User-Agent` header | Parsed server-side. |
| Device class | The `User-Agent` header | Desktop, mobile or tablet — a coarse class, not a model list. |
| Screen size | The tracker | `screen.width` × `screen.height`. Not the viewport. |
| Language | The tracker | `navigator.language`, e.g. `en-GB`. |
| IP address | The request | The visitor's address, as it arrived (from the proxy header you configure, or from the socket). **Not stored.** What is kept is a one-way hash of it — together with the user agent, that hash is the visitor's identifier — plus the readings below. |
| User agent | The `User-Agent` header | **Not stored raw.** What is kept is its reading (browser family and version, system, device) and its part in the visitor's hash. Set `SUMIMI_STORE_RAW=1` to keep the raw string as well — then the versions and the bots we do not know are in there too. |
| Region, subdivision, city | An edge header, or a geolocation database | From a header such as `CF-IPCountry` when you configure one, and from the database you download with `sumimi geoip download` when you have one. **Nothing is looked up without one of the two.** |
| Visitor id | Generated server-side | Sixteen bytes — a one-way hash of the address, the user agent and the site. Not reversible; rotated only if you set `SUMIMI_SESSION_ROTATION`. |
| Session id | Generated server-side | Sixteen bytes — a hash of the visitor and the second the session began. Not reversible. |
| Crawlers | The `User-Agent` header | A crawler is **kept and marked** (`bot-ai-…`, `bot-se-…`, `bot-social-…`, `bot-other-unknown`), so the marked traffic is left out of the numbers unless the dashboard asks for it. Set `SUMIMI_STORE_BOTS=0` and the crawlers are **not kept at all** — the rows never exist. |
| Custom event properties | You | Free-form, stored verbatim. **Your responsibility** — see the warning below. |

## What is never collected

| Never stored, never logged |
| --- |
| Cookies of any kind |
| `localStorage` or `sessionStorage` identifiers |
| Fingerprinting: canvas, audio, fonts, plugins, hardware |
| Precise geolocation |
| The visitor's address in any log — there is no per-request log, and the administrator's log records no addresses |
| Precise viewport measurements |
| Installed fonts or plugin lists |
| Account credentials, form contents, keystrokes, page text |

If a feature ever requires storing something from this list, the feature is
out of scope.

## The visitor identifier {#visitor-identifier}

Analytics needs some way to say "this is the same person as yesterday". Sumimi
does that with **one one-way hash**, and — by default — with a **secret
key**:

```
session_id = HMAC-SHA256(key, scope ‖ address ‖ user_agent)
```

The first sixteen bytes of that digest are the visitor's identifier. It is
written to every row, and the visitor count is the number of distinct
identifiers in the window.

- **It is one-way, and the key is not published.** The hash cannot be turned
  back into an address or a user agent. The *formula* is on this page; the *key*
  is not: it is made on first run, kept in a file beside your instance with mode
  `0600`, and never written into the database, so it does not travel with a backup
  of your data. Somebody who has only the data cannot work out which visitor is
  which.
- **You can see the raw traffic yourself** — it arrives at your server. The
  key does not hide the traffic from you; it keeps the stored data from being
  turned back into people by somebody else.
- **It survives across days**, which is what "unique visitors" means: the same
  person, seen yesterday and today, is one visitor. By default the key is never
  replaced. Set `SUMIMI_SESSION_ROTATION=day` (or `7d`, `30d`) to replace it on a schedule: the identifiers
  of different periods then cannot be correlated, and the visitor count counts
  one visitor per period.
- **It is scoped to one website**: the site's own id is part of the input, so
  the same visitor on two of your sites has two identifiers and the two cannot
  be correlated. A site may choose another scope — `instance`, to merge the sites of
  one instance, or a word of your own, to merge a set of sites wherever they
  run.
- **The address that goes in is the whole IPv4 address, or the /64 of an IPv6
  address.** An IPv6 browser rotates the rest of its address but keeps its /64,
  so the /64 is the part that identifies the connection. IPv4 has no such
  rotation, so the whole address is used — a /24 would merge everyone behind one
  network into a single visitor.

If you would rather have the keyless derivation — the same person has the same
identifier on every server, and an offline import can work it out for itself —
set `SUMIMI_SESSION_KEY=none`. Then the formula is the whole story, and anybody who knows a
visitor's address and user agent can compute their identifier.

The region, the subdivision and the city are worked out of the address before
it is hashed, and what is kept are those readings. Set `SUMIMI_STORE_RAW=1` and the raw address
and the raw user agent are kept as well — that is a site owner's choice, and
it is the only way to get them back. No log line records the address.

## The identity you give the visitor

A site owner can tell the server who a visitor is — their own user id, a
tenant id, a device id. We call it `distinct_id` (it is Umami's name, and Umami's name
is accepted on the wire too).

- **It is stored as it was sent.** It is the one identity the server is
  *given*, and it is yours to give: the visitor's side is hashed instead (see
  [the visitor identifier](#visitor-identifier)). It is never sent anywhere by Sumimi, and it is not part of any count of
  visitors.
- **Nothing is collected unless you send it.** A site that never sends one has
  none — the column is empty for every row.

## Cookies, storage and fingerprinting

- **No cookies.** The tracker never calls `document.cookie` and the collection request is
  sent with `credentials: 'omit'`, so no cookie is attached to it either.
- **No persistent storage.** Nothing is written to `localStorage`, `sessionStorage`, IndexedDB or the
  cache API, so nothing survives between visits on the same browser.
- **No fingerprinting.** The tracker does not touch the canvas, the audio API,
  the font list, the plugin list or any hardware API. The browser and OS are
  classified from the `User-Agent` header on the server.
- **No session replay.** There is no DOM capture, no input recording and no
  screenshot mechanism of any kind.

## Do Not Track and Global Privacy Control

The tracker checks `navigator.doNotTrack` and `navigator.globalPrivacyControl` when the script tag carries `data-do-not-track="true"`. If DNT is `"1"`
or `"yes"`, or GPC is `true`, the tracker returns immediately: no request is made, no
payload is assembled, nothing about the visit leaves the browser.

Note the direction of the protection: the visitor opts out; the site owner
decides whether to honour it, and the default is to send.

## URLs and query strings

The tracker sends the page URL and the referrer in full, and the server splits
them apart: it keeps the path, and the marketing parameters that come out of
the query string. The query string itself is **kept** by default, and so is
the referrer's query — set `SUMIMI_KEEP_QUERY=0` and `SUMIMI_STORE_REFERRER_QUERY=0` to drop them. They are where the
personal data lives (session tokens, email addresses, search terms), and the
marketing parameters do not need them.

```
# what the visitor visits
https://blog.example.com/posts/hello?utm_source=newsletter&email=ada@example.com

# what is stored
url_path = /posts/hello
utm_source = newsletter
```

The server parses the marketing parameters (`utm_source`, `utm_medium`, `utm_campaign`, `utm_content`, `utm_term`) out of
the query string and stores them as their own columns. The ad click ids (`gclid`,
`fbclid`, `msclkid`, `ttclid`, `li_fat_id` — `lifatid` is accepted too — `twclid`) are parsed out of it too,
and their **values are kept by default**, as in Umami: the only thing that
is done with them is to tell a paid search from an organic one at the moment
of collection (a `Google` visit that carries a `gclid` is a paid one). Set `SUMIMI_STORE_CLICK_IDS=0` to
drop the values themselves.

The referrer is treated the same way: the host and the path are kept, and the
query is kept unless you set `SUMIMI_STORE_REFERRER_QUERY=0`.

The query string itself is kept by default — Umami keeps it too, and it is the
one place where a campaign's own parameters end up — set `SUMIMI_KEEP_QUERY=0` to drop it.

## Geography

Sumimi looks up **nothing** unless you give it something to look up. There
are two ways, and both are yours to choose:

1. **An edge header.** A reverse proxy in front of Sumimi sets a header
  containing the region code — typically `CF-IPCountry` from a CDN, or your own — and you
  name that header in `SUMIMI_REGION_HEADER`, or per website in `regionHeader`. It is the most accurate
  answer, and it costs nothing.
2. **A geolocation database.** You download one yourself, with `sumimi geoip download`, and it is
  read from the instance directory at startup. The lookup then gives the region,
  the subdivision, the city and the coordinates of the visitor's address.

Without either of them, no geographic information is recorded at all — not a
region, not a subdivision, not a city. There is no fallback path that
geolocates an address, and the server never downloads a database on its own.

The header wins when both are there: a proxy knows the region exactly, because
it is the one that terminated the connection.

The database is not shipped with Sumimi — it is tens of megabytes and it goes
out of date every month, so downloading it is the site owner's job. The
command prints who to credit, because the licence asks for it.

## The server's own behaviour

- **No calls that carry your data away.** There is no telemetry, no crash
  reporting, no update check, no usage reporting, no third-party script. The
  **only** outbound requests the service makes are the ones you asked for: the
  uptime checks go to the websites you listed, and — if you turned `--ssl` on — the
  certificate is issued and renewed with the ACME provider. The panel also asks
  a website for its icon when it draws the logo, and that request goes to that
  website, not to a third party. Everything else stays on the box. The
  geolocation database is downloaded by you, with `sumimi geoip download`, not by the service.
- **The tracker is always served by your own server.** The script you put on
  your website (`sumimi.js`) is compiled into the server binary and served from your own
  host, so your visitors' browsers never talk to a third party to report a page
  view. The *dashboard* frontend is a separate thing: it is loaded by your own
  administrator's browser, and by default comes from a CDN. Set `SUMIMI_APP_URL=/app` to serve it
  from your own server instead.
- **No per-request log at all.** Nothing about a page view is written to a log
  line — no address, no path, no query string, no user agent. The only log is
  the administrator's: who did what, and when (logins, website changes,
  imports). It records no addresses either.
- **No request bodies in logs.** Payloads are validated and discarded, never
  logged verbatim.
- **Default-deny access.** Statistics and website management require a valid
  token. Only `/api/send`, `/api/collect`, `/api/heartbeat` and `/sumimi.js` are public.
- **Synthetic examples only.** Everything in Sumimi's documentation, tests and
  screenshots uses invented domains and invented data. Real traffic is never
  pasted into the project.

## Custom event properties are your responsibility

> Read this one twice
>
> Custom event properties are free-form data that **you** supply, and they are
> stored exactly as sent. The tracker never attaches anything sensitive on its
> own, but it cannot stop you from attaching something sensitive yourself.

```
# fine — a coarse, non-identifying value
sumimi.track('signup', { plan: 'free', source: 'pricing' });

# NOT fine — this creates personal data in your database
sumimi.track('signup', { email: 'ada@example.com', user_id: 'u-10423' });
```

The moment you put an email address, a phone number, a name or a stable user
id into an event property, you have made your Sumimi installation a system
that processes personal data — and every guarantee on this page stops applying
to it. You would then need your own legal basis, your own retention policy and
your own way to honour access and erasure requests for that data.

If you need to count something about a person, count the *category* they
belong to rather than the person. "Enterprise plan" is a statistic;
"ada@example.com on an enterprise plan" is a record.

## Retention and deletion

Retention is a setting, not an afterthought. Each website has its own `retentionDays`
value, and `0` means "keep forever".

- Set the default for new websites with `SUMIMI_RETENTION_DAYS`.
- Change it for one website with `PUT /api/websites/:id` or the `PUT` equivalent in the dashboard.
- Read it back with `GET /api/websites/:id`.
- Enforce it with `sumimi prune`, scheduled from cron.

To remove a website and everything belonging to it:

```
sumimi erase --db /var/lib/sumimi/sumimi.duckdb 3f2a...

# or through the API
curl -X DELETE https://analytics.example.com/api/websites/3f2a... \
  -H "authorization: Bearer $TOKEN"
```

Erasing a website deletes its sessions and its events as well as the website
record.

## Who can see the data

Only you. The data lives in DuckDB files on the machine you deployed it on — a
main file with the sites, and a file per site with its events. There is no
account with the Sumimi project, no hosted dashboard, no central database and
no third-party processor. The people who can read your analytics data are the
people who can read those files — which means the instance directory's
permissions are the whole access-control story.

Two practical consequences:

- The database files, the JWT secret and the session key should be mode `0600`,
  owned by the service user. The [self-hosting guide](../self-host/) sets that up.
- Back up the session key **separately** from the data, or point `SUMIMI_SESSION_KEY_FILE` at a copy
  kept elsewhere. Restore the data without the key and the identifiers written
  before the restore no longer match the ones written after it — the visitor
  count breaks at that point, while the visit count and everything else carry
  on.
- If you put your site behind a CDN, the CDN sees visitor addresses regardless
  of what Sumimi does. That is outside Sumimi's control, and it is worth
  remembering when you weigh the privacy benefit of running your own analytics.

## Legal notes

Sumimi is Apache-2.0 licensed software. The licence covers the software, not
the data you collect with it, and it makes no statement about the legal basis
on which you may collect data from your visitors. That depends on where you
and your visitors are. A small amount of anonymous, coarse traffic statistics
is treated differently in many jurisdictions from personal data, but the line
moves, and using the defaults described here keeps you on the comfortable side
of it. If you need specific advice, talk to a lawyer in your jurisdiction.

If you are in the European Economic Area or the United Kingdom, the defaults
here are designed to support a position that the processing is anonymous and
therefore outside the scope of the GDPR — but you remain responsible for that
conclusion in your own context, and for your own privacy notice to your
visitors.

## Reporting a problem

If you find something in this software that breaks a promise made on this
page, please report it. Security and privacy issues should be sent to the
maintainer privately rather than opened as a public issue — a public issue
containing a working exploit or a real leaked value helps nobody. The [issue tracker](https://github.com/sumimi-dev/sumimi/issues) is
fine for everything else.

## Summary

| Behaviour | Sumimi |
| --- | --- |
| Cookies | never set |
| `localStorage` identifiers | never used |
| Fingerprinting | never attempted |
| IP address | not stored — only its hash and its readings; `SUMIMI_STORE_RAW=1` keeps it; **never written to a log line** |
| User agent | not stored raw — only its readings; `SUMIMI_STORE_RAW=1` keeps it |
| Visitor identifier | a one-way hash of the address, the user agent and the site — sixteen bytes, rotated only if you set `SUMIMI_SESSION_ROTATION` |
| Session identifier | sixteen bytes — a hash of the visitor and the second the session began |
| URL query strings | **kept** by default (the marketing parameters are still parsed out of them); `SUMIMI_KEEP_QUERY=0` drops the raw query string |
| Do Not Track | sent by default; `data-do-not-track="true"` honours it |
| Global Privacy Control | sent by default; `data-do-not-track="true"` honours it |
| Geography | only from a configured edge header or a database you downloaded, else nothing |
| Outbound calls that carry your data away | none — only the uptime checks you asked for, the certificate if you use `--ssl`, and the favicon the panel asks your own site for |
| Request bodies in logs | never |
| Retention | configurable per website, enforced by `sumimi prune` |
| Erasure | `sumimi erase` and `DELETE /api/websites/:id` |

Sumimi is an independent open-source project, an open-source alternative to
Umami that implements the Umami v2 HTTP API. Apache-2.0 licensed.

---

Sumimi is an independent open-source project, an open-source alternative to Umami that
      implements the Umami v2 HTTP API. Apache-2.0 licensed.
