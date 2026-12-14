# The dashboard's tests

The dashboard is six thousand lines of JavaScript, and it is the part of the
product a reader looks at first. These tests drive it.

**They are black-box** ⇒ ⇒ — a test never reaches into the panel's own code ⇒
⇒ — it asks three questions and holds the answers against each other ⇒ ⇒:

| the account | how the test reads it |
| --- | --- |
| **the console** | the product's own trace — every request, every state change, every error (`[sumimi] …`) |
| **the page** | what the dashboard drew |
| **the API** | what the server said |

A number that disagrees with itself is a bug, and the test says which of the
three accounts it is.

## The four suites

**One test answers one question** ⇒ ⇒ (the rule comes from x-cmd/nameprice's
#25 ⇒ ⇒) ⇒ ⇒.

| suite | what it answers | where | how |
| --- | --- | --- | --- |
| **unit** | is the arithmetic right? | `unit/` | the dashboard hands its pure part to the window; the test reads it from there |
| **api** | does the server answer what it says? | `../service/tests/` (Rust) | a fixed dataset, the numbers worked out by hand |
| **app** | is the panel telling the truth? | `apptest/` | a browser drives the real dashboard; the console, the page and the API are held against each other |
| **e2e** | does the page open, and does a click do anything? | `e2e/` | the same browser, without comparing anything with the API |

## What is here

| what | where |
| --- | --- |
| the browser — a real Chrome, over the debugging port | `lib/browser.ts` |
| a throwaway instance — seeded, served, and thrown away | `lib/instance.ts` |
| the tests | `unit/`, `apptest/`, `e2e/` |

**The app and the e2e suites share the instance** ⇒ ⇒ — each test makes its
own, so the tests cannot tread on each other ⇒ ⇒.

## Running it

```bash
cargo build --workspace          # the binary under test
cd tests && deno task test
```

**It needs Chrome** ⇒ ⇒ — the same one a reader would use ⇒ ⇒ — and nothing
else ⇒ ⇒ (no database server, no network, no fixture files ⇒ ⇒ — each test
makes its own instance in a temporary directory and takes it away ⇒ ⇒).

Set `CHROME` if the browser is not in the usual place.

**The instance serves the frontend in this repository** ⇒ ⇒ — not the copy on
the CDN ⇒ ⇒ — so the tests drive the code that is being written ⇒ ⇒.

## The clock is frozen

The seed's data is as of a fixed moment, and the page's clock is frozen at
that same moment ⇒ ⇒ — so the window the page asks for is a window the test
knows, and the numbers are the same on every machine ⇒ ⇒.

```ts
const instance = await startInstance({ days: 60 });   // two periods of data
instance.clock = Date.now();                          // or a moment of your own
```

## The fixed process

**Every bug in the webapp is caught the same way** ⇒ ⇒ (one procedure ⇒ ⇒ — not
one per person ⇒ ⇒) ⇒ ⇒.

1. **Turn the switch on** ⇒ ⇒ — the instance's debug mode ⇒ ⇒ (the settings
   page ⇒ ⇒, or the sidebar's "debug" ⇒ ⇒) ⇒ ⇒. **It makes the panel write
   what it does into the console** ⇒ ⇒ — one line per thing ⇒ ⇒.
2. **Drive it** ⇒ ⇒ — a browser over the debugging port ⇒ ⇒ (the app suite's
   `Browser` ⇒ ⇒) ⇒ ⇒.
3. **Read the log** ⇒ ⇒ — `browser.logs()` ⇒ ⇒ — **the numbers the panel
   drew, the window it asked for, every request it made** ⇒ ⇒.
4. **Hold them against the truth** ⇒ ⇒ — the API's own answer for the same
   window ⇒ ⇒ (`tests/apptest/log_test.ts` ⇒ ⇒) ⇒ ⇒.
5. **A mismatch is a bug** ⇒ ⇒ — and the relation that broke says where ⇒ ⇒
   (the visits are never more than the page views ⇒ ⇒; a bounced visit is a
   visitor ⇒ ⇒).

```
deno task verify      # the suites, then the sweep over the screens
```

**The log's shape is fixed** ⇒ ⇒ — `[sumimi] <what> <json>` ⇒ ⇒ — so a test
can read it without asking the browser for anything ⇒ ⇒.

## The rules

1. **Wait for the trace, not for the DOM.** The numbers of the last load are
   still on the screen — reading them tells you nothing about this load.
   Wait for the line in the console.
2. **Every navigation carries a new address.** The same address does not
   reload the page, and the last test's page — and its log — stays.
3. **The log never leaves the machine.** It is the browser's console; the
   people who read this product are people reading their own data, and what
   they read is not theirs to send.

## Adding a test

```ts
Deno.test("the range button asks for a different window", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(`${instance.url}/#view=site&site=${instance.websiteId}&range=30d`);
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();

    await browser.clearLogs();
    await browser.click('[data-range="7d"]');
    await browser.waitForLog(/the window changed/);

    const asked = await browser.logsMatching(/\/stats\?/);
    assertEquals(asked.length > 0, true, "the page asked for the summary");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
```

**The file is `*_test.ts`** ⇒ ⇒ — the same shape as the tracker's tests ⇒ ⇒.
