// The bar on the left: **what it says is where you are.**
//
// The sidebar has two lists — the pages (the wall, the health page, the
// settings) and the websites. **Both say where the reader is** — a highlighted
// item means "you are here". A highlight that is wrong is worse than no
// highlight: the reader believes the bar and looks in the wrong place.
//
// This test walks the views and asks the bar what it says.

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

/** What the bar says: the active page link, the active website, the links. */
async function bar(browser: Browser) {
  return await browser.eval<{
    pages: string[];
    activePage: string;
    activeSite: string;
    hasDebug: boolean;
  }>(`(() => {
    const links = Array.from(document.querySelectorAll('.side-list .side-link'));
    const active = links.filter(l => l.classList.contains('is-active'));
    const sites = Array.from(document.querySelectorAll('.side-site'));
    const activeSite = sites.filter(s => s.classList.contains('is-active'));
    return {
      pages: links.map(l => (l.textContent || '').trim()),
      activePage: active.map(l => (l.textContent || '').trim()).join(','),
      activeSite: activeSite.map(s => (s.querySelector('.side-site-name') || {}).textContent || '').join(','),
      hasDebug: links.some(l => (l.textContent || '').trim() === 'Debug')
    };
  })()`);
}

Deno.test("the bar says where the reader is", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));

    // --- the wall ---
    await browser.goto(`${instance.url}/?cb=${Date.now()}`);
    await browser.waitForSettled();
    let said = await bar(browser);
    assertEquals(said.activePage, "Overview", "the wall says the wall");
    assertEquals(said.activeSite, "", "no website is open on the wall");
    assertEquals(said.hasDebug, false, "there is no debug page to go to");

    // --- a website's page ---
    await browser.goto(
      `${instance.url}/?cb=${Date.now()}#view=site&site=${instance.websiteId}&range=30d`,
    );
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();
    said = await bar(browser);
    // **The website's page belongs to the wall** ⇒ ⇒ (the wall is the list of
    // the websites ⇒ ⇒ — so the wall says so ⇒ ⇒) ⇒ ⇒.
    assertEquals(said.activePage, "Overview", "the website's page says the wall");
    assertEquals(said.activeSite, "Example Blog", "the website says itself");

    // --- the health page ---
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=status`);
    await browser.waitForSettled();
    said = await bar(browser);
    assertEquals(said.activePage, "Health", "the health page says itself");
    assertEquals(said.activeSite, "", "no website is open on the health page");

    // --- the settings ---
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=settings`);
    await browser.waitForSettled();
    said = await bar(browser);
    assertEquals(said.activePage, "Settings", "the settings say themselves");
    assertEquals(said.activeSite, "", "no website is open on the settings");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
