# `js/` — the tracker and the dashboard frontend

Two independent, dependency-free files. No build step, no npm, no bundler: the file in
this directory is the file that is served.

| File             | What it is                                                    | Served at         |
| ---------------- | ------------------------------------------------------------- | ----------------- |
| `sumimi.js`      | The tracker you put on **your own website**.                   | `/sumimi.js`     |
| `sumimi-app.js`  | The Sumimi **dashboard** frontend.                            | `/app/sumimi-app.js` |
| `sumimi.css`     | The dashboard stylesheet.                                      | `/app/sumimi.css`   |

---

## `sumimi.js` — the tracker

### Install

```html
<script defer src="https://analytics.example.com/sumimi.js"
        data-website-id="0f8fad5b-d9cb-469f-a165-70867728950e"></script>
```

That is the whole installation. The tracker is served by your own Sumimi instance, so
there is no third party in the request path.

The tracker is one dependency-free file of plain ES5 JavaScript — no build step, no
npm, no bundler. It reports Umami's full field set, including the Core Web Vitals
(`lcp`, `inp`, `cls`, `fcp`, `ttfb`), and it works with single page applications.

### Attributes

| Attribute          | Meaning                                                        | Default        |
| ------------------ | -------------------------------------------------------------- | -------------- |
| `data-website-id`  | The website id (UUID). Required unless `data-website` is given.  | —              |
| `data-website`     | The website domain, instead of an id.                           | —              |
| `data-api-url`     | Where to send the hits.                                          | the script's own origin |

There is no opt-in for the query string: it is always sent, because the server parses
the marketing parameters out of it. See [the query string](#the-query-string) below.

### Custom events

```html
<script>
  sumimi.track('signup', { plan: 'pro' });        // a custom event
  sumimi.track('click', { button: 'buy' }, 'cta'); // with a tag
  sumimi.identify({ plan: 'pro' });               // attaches data to the current session
  sumimi.pageview();                              // a manual page view
</script>
```

`window.umami` is an alias for `window.sumimi`, so existing Umami snippets keep working.

### What it sends

Every page view is one row with Umami's field set:

```json
{
  "type": "event",
  "payload": {
    "website": "0f8fad5b-d9cb-469f-a165-70867728950e",
    "url": "/blog/post?utm_source=newsletter&utm_campaign=spring",
    "referrer": "https://news.ycombinator.com/item?id=1",
    "title": "My post",
    "hostname": "example.com",
    "language": "en-US",
    "screen": "1920x1080",
    "lcp": "1500.5",
    "inp": "120",
    "cls": "0.05",
    "fcp": "800",
    "ttfb": "123.5"
  }
}
```

| Field      | What it is                                                        |
| ---------- | ----------------------------------------------------------------- |
| `website`  | The id or the domain you configured. The only required field.       |
| `url`      | The **full** current URL: the path *and* the query string.         |
| `referrer` | `document.referrer`, in full. An empty string when there is none.   |
| `title`    | `document.title`.                                                  |
| `hostname` | `location.hostname`.                                               |
| `language` | `navigator.language`.                                              |
| `screen`   | `<width>x<height>` of the screen (not the viewport).                |
| `name`     | The custom event name. Only for `track()`.                          |
| `tag`      | The custom event tag. Only for `track()`.                           |
| `data`     | The custom event payload, as given.                                 |
| `lcp`      | Largest Contentful Paint, in milliseconds.                          |
| `inp`      | Interaction to Next Paint, in milliseconds.                         |
| `cls`      | Cumulative Layout Shift, as a ratio.                                |
| `fcp`      | First Contentful Paint, in milliseconds.                            |
| `ttfb`     | Time to First Byte, in milliseconds.                                |

The five metrics are sent as strings — the server parses them itself. Every other
field is sent exactly as the browser reported it.

The **browser family, browser version, operating system, OS version and device class
are derived server-side** from the `User-Agent` header. Nothing is fingerprinted in
the browser: no canvas, no audio, no font list, no hardware probing.

### The web vitals

The tracker measures the Core Web Vitals with `PerformanceObserver`:

| Metric | Source                                                    |
| ------ | --------------------------------------------------------- |
| `lcp`  | `largest-contentful-paint` — the last candidate            |
| `fcp`  | `paint` — the `first-contentful-paint` entry               |
| `cls`  | `layout-shift` — the worst session window (see below)      |
| `inp`  | `event` with a `durationThreshold` — the longest interaction |
| `ttfb` | `PerformanceNavigationTiming.responseStart`                |

`cls` is the *worst session window*, as the specification defines it: shifts that
follow each other closely are summed into one window, and the worst window is the
score. Shifts that follow a user interaction (`hadRecentInput`) are ignored.

The metrics are only known once the page has been painted, so the page view is sent
when the document becomes hidden (`visibilitychange`) or the page is closed
(`pagehide`) — with `navigator.sendBeacon`, so it survives the unload. A page view is
never sent twice.

### Single page applications

The tracker patches `history.pushState` and `history.replaceState` and listens for
`popstate`, so every route change of an SPA is recorded as its own page view.

**Both sides of a navigation are counted.** When you leave a route, that route's
page view is sent straight away — with the metrics it had — and the route you
arrive at is sent when you leave *it*. So a session that visits three routes
reports three page views, and the landing page is never lost:

```
/            ← the landing page, sent when the first navigation happens
/route-1     ← sent when the second navigation happens
/route-2     ← sent when the tab is closed
```

A page view is never sent twice: the tracker keeps one flag per page, so a page
that has been reported is not reported again — not on the next `pagehide`, not on
the next `visibilitychange`.

**The metrics belong to the document, not to the route.** A single page
application that changes its route does not load a new document — it keeps the
one it loaded, and the Core Web Vitals keep describing *that* document. So every
page view of a document reports the **same** document-level numbers: they are
measured once and frozen, and a route change reports the document's metrics, not
a partial set of its own.

Without this, a visitor who browses three routes of an SPA would report the same
document's LCP three times with three different values, and every average would
be wrong.

### The query string

The query string **is** sent, in full, and so is the full referrer. The server does
the splitting: it separates the path from the query, and it parses the marketing
parameters out of the query string:

`utm_source`, `utm_medium`, `utm_campaign`, `utm_content`, `utm_term`, and the ad
click ids `gclid`, `fbclid`, `msclkid`, `ttclid`, `lifatid`, `twclid`.

The referrer is split the same way, into its host, its path and its query.

### What it does **not** do

* no cookies, no `localStorage`, no fingerprinting;
* nothing at all when the visitor has Do Not Track or Global Privacy Control enabled;
* no third-party requests — the hits go to your own server;
* it never throws: a failure in the tracker cannot break the page it is on.

### Deployment recipes

**1. Self-hosted (recommended)** — the tracker is served by your Sumimi instance at
`/sumimi.js`, from the same origin as the API. Nothing else to do, and no
cross-origin request is ever made.

```html
<script defer src="https://analytics.example.com/sumimi.js"
        data-website-id="0f8fad5b-d9cb-469f-a165-70867728950e"></script>
```

**2. From your own CDN** — copy `sumimi.js` into your static bucket and point the
`data-api-url` attribute at your server:

```html
<script defer src="https://cdn.example.com/sumimi.js"
        data-api-url="https://analytics.example.com"
        data-website-id="0f8fad5b-d9cb-469f-a165-70867728950e"></script>
```

**3. Several websites, one instance** — create one website per domain and use its id.
The domain is optional, but it makes the dashboard easier to read.

```html
<script defer src="https://analytics.example.com/sumimi.js"
        data-website="blog.example.com"></script>
```

**4. Behind a reverse proxy** — nothing special; the proxy only needs to pass
`POST /api/send` through. Do not cache `/api/send` (the service already sends
`Cache-Control: public, max-age=300` for the tracker file itself).

**A note on cross-origin deployments.** The tracker posts `application/json`, which
browsers only allow across origins after a CORS preflight. If you serve the tracker
from a different origin than your API (recipes 2 and 3), your server must answer the
`OPTIONS` preflight for `POST /api/send`. Serving the tracker from the Sumimi
instance itself (recipe 1) needs no CORS setup at all.

---

## `sumimi-app.js` — the dashboard frontend

The backend serves a very small HTML document at `/`:

```html
<link rel="stylesheet" href="/app/sumimi.css">
<script src="/app/sumimi-app.js" defer></script>
```

Both files are served from this directory at runtime. To serve them from a CDN instead,
set `SUMIMI_APP_URL` to the CDN base URL and make sure the CDN serves them with the same
paths (`<base>/sumimi-app.js`, `<base>/sumimi.css`):

```bash
SUMIMI_APP_URL=https://cdn.example.com/sumimi \
  sumimi-server serve --db /var/lib/sumimi/sumimi.duckdb
```

The frontend talks to the API on its own origin by default. When it is hosted on a CDN,
tell it where the API is — either with a query parameter on the dashboard URL
(`https://analytics.example.com/?api=https://api.example.com`) or with a meta tag:

```html
<meta name="sumimi-api-url" content="https://api.example.com">
```

The frontend stores the **admin token** in `localStorage` under `sumimi.token` so a reload
keeps you logged in. That is the dashboard's own credential — completely separate from
the tracker, which stores nothing at all.

### The two views

There is **no page navigation**: the dashboard is one document with two layers.

| View | What it is | How you get there |
| --- | --- | --- |
| **The wall** (大屏) | Every website is one panel on a single canvas: its four numbers, its curve, and three small breakdowns. | It is what opens. |
| **The site view** (信息站) | The Umami-shaped detail view: five metrics, the traffic chart, nine breakdowns, the session and event logs. | Click a panel of the wall — it opens over the wall, centred. |

The wall refreshes itself every thirty seconds (the button in the top bar turns it off),
and it never refreshes while a site view is open.

### The look

A **monitoring wall**: a deep, cool ink, a faint grid over the canvas, panels with
corner brackets and a number of their own, and a clock. The three hues do three jobs —
**orange** is the brand and the "this one" accent, **blue** is the data, **purple** is
the comparison (the previous period on the chart). There is no sunset in it and no neon
either: it is an instrument panel, not a game.

**Dark is the default.** The light theme is the same three hues on a cool slate; the
button in the top bar switches between them and the choice is kept.

### The information screen

A **second view for one website**: the whole window, one screen, no scrolling —
the numbers, the curve and the rankings big enough to read from across a room.
It is what a television shows.

* **Open it** from a panel of the wall (the `TV` button on the panel), or by
  pointing a browser at `/?view=tv&site=<id>`;
* **Full screen** is one button away, and the **rotation** moves on to the next
  website every 15, 30 or 60 seconds — so one screen can show every site;
* `Escape` goes back to the wall.

The URL carries the website and the rotation, so the television can be pointed
at it and left there.

### Filtering

**Clicking a row in a breakdown filters the whole view by it.** The backend has had
these six dimensions for a long time — page, source, browser, OS, device, region — and
the dashboard now uses them. The filters in force show as chips at the top of the site
view; each one can be taken off, or all of them at once.

### The window — and whose window it is

Presets (24 hours, 7 days, 30 days, 90 days, 6 months, a year, 2 years, 3 years,
**everything**) and a custom range of two dates.

**The window belongs to whoever is on screen.** The wall has its own, in the wall's
header; every website has its own, in its view. They are remembered separately (the
wall's in the URL, each website's on this machine), so clicking a website gives you
*its* window — and *its* change, against its own previous period — not the wall's.

**Everything** has no earlier period, so that window shows no change.

Every metric on the screen is compared with the period of the same length immediately
before it: the tiles carry the change, and the chart draws the previous period as a
dashed line (the **Compare** button turns that line off).

### The chart

Hovering shows what the bucket was and what it held: the interval (an hour, or a
day), the pageviews, and the same bucket in the period before with the change
between them. **Clicking a bucket narrows the window to it** — the window is two
numbers, so nothing new is needed on the server.

### Sharing a view

The URL's hash carries what a reader would want to share — the website, the window, the
filters and the layout. It never carries anything secret; the token stays in
`localStorage`.

### One website's configuration

The **gear** in the site view (and in the information screen) opens it:

* the website's own fields — name, domain, retention, the header the region comes
  from;
* **the switches the server keeps for it** — twelve of them, each one tri-state
  (the instance's default, on, off). The list comes from `/api/switches`, which is
  the same list the API validates against — and it carries **the instance's
  default for each one**, so "the default" is never a word without a value
  behind it;
* **the window it opens with**;
* **the panels its information screen shows**.

### The information screen's panels

The screen is a configuration, not a fixed layout: the numbers, the curve, the
comparison and the three rankings can each be turned off, on the screen itself.
Which ones are on is remembered with the website's view.

### The order of the websites

The wall's panels can be **dragged into another order** — the number in the
corner is the handle. The order belongs to the **instance** (`/api/dashboard`),
so the television and the laptop show the same wall.

### The self-check

The **Status** button in the top bar opens the instance's own health: the room
left on the disk the data is on, the memory the process is holding against its
budget, how busy the machine is, and what the writer is doing — plus the
samples of the last two hours, one a minute.

**The warnings are said while there is still room.** The disk warns when the
free space falls below `SUMIMI_WARN_DISK_PERCENT` (30% by default) and the
memory when the process passes `SUMIMI_WARN_MEMORY_PERCENT` (80%). A warning
also sits at the top of the dashboard, so it is said as soon as the dashboard
opens.

### The instance's own settings

The **Instance** button in the top bar opens the defaults every website starts
from. The environment is where they start; what is set here wins, takes effect
at once, and survives a restart.

**The defaults are the ones Umami has** — measured on a real Umami v2.20.2
instance — so an instance that came from Umami keeps collecting the same thing
and the numbers do not drift after the migration. The **The defaults Umami
has** button puts them back.

### The export

**CSV** downloads what is on the screen — the metrics, every breakdown, the sessions and
the event log — as one file. It is built in the browser; the server is not asked.

