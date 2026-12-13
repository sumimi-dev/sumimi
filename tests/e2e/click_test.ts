// The e2e suite: **a click has to do something.**
//
// The app suite asks whether the reaction is *right* — this one asks whether
// there is a reaction at all. **A button that does nothing is a dead button**
// — and a reader finds out the hard way.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/** The session and the clock, planted before the dashboard reads them. */
function plant(token: string, asOf: number): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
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

/** Open a page and wait until it has settled. */
async function open(browser: Browser, url: string): Promise<void> {
  await browser.goto(url);
  await browser.waitForSettled();
}

Deno.test("clicking a row filters the view", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    // **The reader clicks a row** ⇒ ⇒ — the top page of the seeded site ⇒ ⇒.
    const clicked = await browser.eval<boolean>(`(() => {
      const card = document.querySelector('.card-search').closest('.card');
      const row = card.querySelector('tbody tr');
      if (!row) return false;
      row.click();
      return true;
    })()`);
    assertEquals(clicked, true, "there was a row to click");

    await browser.waitForSettled();

    // **And the view says it is filtered** ⇒ ⇒ (a chip, and the address ⇒ ⇒).
    const filtered = await browser.eval<{
      chips: number;
      hash: string;
    }>(`({
      chips: document.querySelectorAll('.filter-bar .chip').length,
      hash: location.hash
    })`);

    assertEquals(filtered.chips, 1, "the filter is shown");
    assertEquals(filtered.hash.includes("f="), true, `the address says: ${filtered.hash}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("clicking the range button changes the window", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    const before = await browser.eval<string>("location.hash");

    // **The reader picks another length** ⇒ ⇒.
    await browser.click('[data-range="7d"]');
    await browser.waitForSettled();

    const after = await browser.eval<string>("location.hash");
    assertEquals(after.includes("range=7d"), true, `the address says: ${after}`);
    assertEquals(after !== before, true, "the address changed");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("typing in a search narrows the list", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    // **The reader types** ⇒ ⇒ — and the list narrows ⇒ ⇒.
    await browser.eval(`(() => {
      const input = document.querySelector('.card-search');
      input.value = 'pricing';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    })()`);
    await browser.waitFor(
      `(() => {
        const card = document.querySelector('.card-search').closest('.card');
        const rows = card.querySelectorAll('tbody tr');
        return rows.length === 1 && rows[0].textContent.includes('pricing');
      })()`,
    );

    const row = await browser.eval<string>(`(() => {
      const card = document.querySelector('.card-search').closest('.card');
      return card.querySelector('tbody tr').textContent.trim();
    })()`);
    assertEquals(row.includes("pricing"), true, `the row says: ${row}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});
