# The debugging tools

Three scripts, for the two jobs a bug report needs: **pointing at the piece
of the page that is wrong**, and **reading what the page knows about itself**.

Nothing here is part of the product. The dashboard itself only hands over
what it already knows (`window.SUMIMI_DEBUG` — the state, the requests, the
errors); the picker, the browser and the delivery all live outside it.

## The picker

`scripts/debug-proxy.mjs` is a small proxy in front of an instance. It plants
the session token in the browser (the dashboard keeps it in `localStorage`, so
a fresh browser would only see the login form) and, with `--debug`, it also
injects `scripts/debug-layer.js`.

```bash
node scripts/debug-proxy.mjs --port 3998 --upstream 3996 --token <jwt> --debug
```

Open `http://127.0.0.1:3998/` in a browser, press **Alt+Shift+D** (or click the
small button in the corner) and drag a rectangle over whatever is wrong. What
is inside it is collected — the elements and their text, the numbers of the
tiles and the table rows, the state of the page, every request with its
status and size, the timings, the errors — and handed over two ways:

- **the clipboard** (so it can be pasted into an issue);
- **the instance's log** (`POST /api/logs`, an endpoint the instance already
  has — the server does not change), so it can be read back later.

The bundle is shown on the page as well, so it can be read without pasting it
anywhere.

Options: `--slow <ms>` (hold the page's "complete" state, so a linter that
waits for the page to settle measures it after the data arrived), `--lang`,
`--theme`, `--inject <file>`.

## The browser

`scripts/debug-browser.mjs` opens a **visible** Chrome and drives it over the
debugging port, so that the person looking at the screen and the agent
looking at the same page see the same thing.

```bash
node scripts/debug-browser.mjs launch                 # open the window
node scripts/debug-browser.mjs goto <url>             # go somewhere
node scripts/debug-browser.mjs click <x> <y>          # click a point
node scripts/debug-browser.mjs drag <x1> <y1> <x2> <y2>
node scripts/debug-browser.mjs move <x> <y>
node scripts/debug-browser.mjs type <text>
node scripts/debug-browser.mjs eval <js>               # run something, print it
node scripts/debug-browser.mjs state                  # what the page knows
node scripts/debug-browser.mjs shot <out.png> [x,y,w,h]
node scripts/debug-browser.mjs dom <selector>
node scripts/debug-browser.mjs text <selector>
node scripts/debug-browser.mjs console                # what the page said
```

The coordinates are in CSS pixels of the viewport. `shot` takes a clip, so a
region can be captured on its own.

**The window is visible on purpose.** The rule that goes with it: the mouse
only moves when somebody asked for it, and it is said out loud first.

## The instance's own debug page

The same picker, in the outer layer around an iframe of the dashboard, served
by the instance itself and behind a `debug` switch — that is mneme#370, and
it is not in this repository yet.
