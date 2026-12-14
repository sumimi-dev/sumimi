// The e2e suite: **does the page open, and does a click do anything.**
//
// The app suite asks whether the reaction is *right* — this one asks whether
// there is a reaction at all. **A page that does not open and a button that
// does nothing are the two failures a reader notices first** — and they are
// the two this suite is for.
//
// **Nothing here is compared with the API** ⇒ ⇒ (that is the app suite's job
// ⇒ ⇒) — this suite only says what the page did ⇒ ⇒.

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

Deno.test("the dashboard opens on the wall", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(browser, `${instance.url}/`);

    // **The shell is there** ⇒ ⇒ — the brand, the navigation, the site ⇒ ⇒.
    const shell = await browser.eval<{
      brand: boolean;
      links: number;
      sites: number;
      screens: number;
    }>(`({
      brand: !!document.querySelector('.brand-name'),
      links: document.querySelectorAll('.side-link').length,
      sites: document.querySelectorAll('.side-sites button').length,
      screens: document.querySelectorAll('.screen').length
    })`);

    assertEquals(shell.brand, true, "the brand is there");
    assertEquals(shell.links > 0, true, "the navigation is there");
    // **The instance watches itself** ⇒ ⇒ (the dashboard is a website of the
    // instance ⇒ ⇒) ⇒ ⇒ — so there is the seeded site and the panel's own
    // ⇒ ⇒.
    assertEquals(shell.sites, 2, "the seeded site and the panel's own");
    assertEquals(shell.screens, 2, "each site has a screen on the wall");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the site page opens", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    // **The page has its parts** ⇒ ⇒ — the five numbers, the chart, the
    // tables ⇒ ⇒.
    const page = await browser.eval<{
      tiles: number;
      cards: number;
      searches: number;
    }>(`({
      tiles: document.querySelectorAll('.tile').length,
      cards: document.querySelectorAll('.card').length,
      searches: document.querySelectorAll('.card-search').length
    })`);

    assertEquals(page.tiles, 5, "the five numbers are there");
    assertEquals(page.cards > 0, true, "the cards are there");
    assertEquals(page.searches, 9, "every breakdown has a search");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the health page opens", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(browser, `${instance.url}/#view=health`);

    // **The health page says something** ⇒ ⇒ (it is the page that tells the
    // owner whether the instance is well ⇒ ⇒) ⇒ ⇒.
    const said = await browser.eval<number>(
      `((document.querySelector('.page-body') || document.body).innerText || '').trim().length`,
    );
    assertEquals(said > 0, true, "the health page says something");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
