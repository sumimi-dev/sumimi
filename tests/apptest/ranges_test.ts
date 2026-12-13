// The window — **what the reader asks for, and what the page asks the server for.**
//
// The wall shows one window at a time, and the reader changes it: a different
// length, an older period ⇒ ⇒ ⇒ — and every change has to reach the server as
// a new window ⇒ ⇒ ⇒.
//
// **The test clicks the button and reads the trace** ⇒ ⇒ — the trace is the
// product's own account of what it asked for ⇒ ⇒ — so the test checks the
// product's own words, not the browser's timing ⇒ ⇒.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/**
 * The session and the clock, planted before the dashboard reads them.
 *
 * **The token is the session** ⇒ ⇒ — the dashboard keeps it in the browser's
 * own storage ⇒ ⇒ — and **the frozen clock is the window** ⇒ ⇒ — the same
 * moment the seed made its data as of ⇒ ⇒.
 */
function plant(token: string, asOf: number): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    (() => {
      const FIXED = ${asOf};
      const Real = Date;
      class Frozen extends Real {
        constructor(...args) { super(...(args.length ? args : [FIXED])); }
        static now() { return FIXED; }
      }
      globalThis.Date = Frozen;
    })();
  `;
}

/** The window the page asked the server for — read out of the trace. */
async function askedFor(browser: Browser): Promise<{ start: number; end: number }[]> {
  const asked = await browser.logsMatching(/\/stats\?/);
  return asked.map((entry) => ({
    start: Number(entry.text.match(/startAt=(\d+)/)?.[1]),
    end: Number(entry.text.match(/endAt=(\d+)/)?.[1]),
  }));
}

/** Open the dashboard on a site, and wait until it has settled. */
async function open(browser: Browser, url: string): Promise<void> {
  await browser.goto(url);
  await browser.waitForLog(/load the site/);
  await browser.waitForSettled();
}

Deno.test("the range button asks for a different window", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    const url = `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`;
    await open(browser, url);

    // **The reader picks another length** ⇒ ⇒ — the button carries the length
    // in its own attribute ⇒ ⇒ (the label is a translation, the attribute is
    // not ⇒ ⇒).
    await browser.clearLogs();
    await browser.click('[data-range="7d"]');
    await browser.waitForLog(/the window changed/);
    await browser.waitForSettled();

    // **And the page asks the server for that window** ⇒ ⇒ — seven days back
    // from the frozen clock, to the second ⇒ ⇒.
    const window = instance.window(7);
    const asked = await askedFor(browser);
    assertEquals(asked.length > 0, true, "the page asked for the summary");
    for (const one of asked) {
      assertEquals(one.start, window.start);
      assertEquals(one.end, window.end);
    }

    // **And the address bar says so too** ⇒ ⇒ — the window belongs to whoever
    // is on screen ⇒ ⇒, and a reader who copies the link gets the same
    // window ⇒ ⇒.
    const hash = await browser.eval<string>("location.hash");
    assertEquals(hash.includes("range=7d"), true, `the hash says: ${hash}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the arrow moves the window back", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    const url = `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`;
    await open(browser, url);

    // **The reader steps back one period** ⇒ ⇒ — the window moves, its length
    // does not ⇒ ⇒.
    await browser.clearLogs();
    await browser.click(".range-step");
    await browser.waitForLog(/the window moved/);
    await browser.waitForSettled();

    // **A period back is thirty days back** ⇒ ⇒ — the window the reader sees
    // is the one before the one they had ⇒ ⇒.
    const window = instance.window(30);
    const asked = await askedFor(browser);
    assertEquals(asked.length > 0, true, "the page asked for the summary");
    for (const one of asked) {
      assertEquals(one.start, window.start - 30 * 86400000);
      assertEquals(one.end, window.end - 30 * 86400000);
    }
  } finally {
    await browser.close();
    await instance.stop();
  }
});
