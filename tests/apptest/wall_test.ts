// The wall — **what the dashboard draws, against what the server said.**
//
// The product has a number for every window, and it says it in three places
// ⇒ ⇒ ⇒ — the server's answer, the trace's line, and the tile on the screen
// ⇒ ⇒ ⇒ — and the app test is where the three are held against each other
// ⇒ ⇒ ⇒.
//
// **The test drives the real dashboard** ⇒ ⇒ — a browser, the real frontend,
// the real API ⇒ ⇒ — and it reads three things ⇒ ⇒ ⇒ — **the console (what the
// product says it did), the page (what it drew), and the API (what the server
// said)** ⇒ ⇒ ⇒.
//
// **The clock is frozen** ⇒ ⇒ — at the seed's clock ⇒ ⇒ — so the window the
// page asks for is the window the test knows ⇒ ⇒, and the numbers are the
// same on every machine ⇒ ⇒.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/** The language the test reads the dashboard in — the labels are the handles. */
const LANGUAGE = "en";

/** What the server says about a window. */
interface Metric {
  value: number;
  change: number | null;
}

interface Stats {
  bounces: Metric;
  pageviews: Metric;
  views: Metric;
  visitDuration: Metric;
  visitors: Metric;
}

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
    try { localStorage.setItem('sumimi.lang', ${JSON.stringify(LANGUAGE)}); } catch (e) {}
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

/** The tiles on the wall — the label is the handle, the value is the answer. */
async function tiles(browser: Browser): Promise<Record<string, string>> {
  return await browser.eval<Record<string, string>>(`(() => {
    const out = {};
    for (const tile of document.querySelectorAll('.tile')) {
      const label = tile.querySelector('.tile-label span:last-child');
      const value = tile.querySelector('.tile-value');
      if (!label || !value) continue;
      out[label.textContent.trim()] = value.textContent.trim();
    }
    return out;
  })()`);
}

Deno.test("the wall's numbers are the server's numbers", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();

    const window = instance.window(30);
    const stats = await instance.api<Stats>(
      `/api/websites/${instance.websiteId}/stats?startAt=${window.start}&endAt=${window.end}`,
    );
    const drawn = await tiles(browser);

    // **The numbers on the wall are the numbers the server sent** ⇒ ⇒ — the
    // seeded data is small on purpose ⇒ ⇒ (a small number is written out, so
    // the tile and the answer can be compared exactly ⇒ ⇒).
    assertEquals(drawn["Pageviews"], String(stats.pageviews.value));
    assertEquals(drawn["Visitors"], String(stats.visitors.value));
    assertEquals(drawn["Views"], String(stats.views.value));
    assertEquals(drawn["Bounced visits"], String(stats.bounces.value));
    assertEquals(drawn["Avg. visit duration"], `${stats.visitDuration.value}s`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the page asks for the window the clock says", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();

    // **The trace says which window the page asked for** ⇒ ⇒ — and the window
    // is the frozen clock's ⇒ ⇒ (thirty days back, to the second ⇒ ⇒).
    const asked = await browser.logsMatching(/\/stats\?/);
    assertEquals(asked.length > 0, true, "the page asked for the summary");

    const window = instance.window(30);
    for (const entry of asked) {
      const start = entry.text.match(/startAt=(\d+)/)?.[1];
      const end = entry.text.match(/endAt=(\d+)/)?.[1];
      assertEquals(start, String(window.start), "the window it started at");
      assertEquals(end, String(window.end), "the window it ended at");
    }

    // **And the state says the same thing** ⇒ ⇒ — the page's own view of the
    // window it is showing ⇒ ⇒.
    const state = await browser.state() as {
      window?: { start?: number; end?: number };
    } | null;
    assertEquals(state?.window?.start, window.start);
    assertEquals(state?.window?.end, window.end);
  } finally {
    await browser.close();
    await instance.stop();
  }
});
