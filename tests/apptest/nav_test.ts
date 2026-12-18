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
    assertEquals(said.activePage, "Site overview", "the wall says the wall");
    assertEquals(said.activeSite, "", "no website is open on the wall");
    assertEquals(said.hasDebug, false, "there is no debug page to go to");

    // --- a website's page ---
    await browser.goto(
      `${instance.url}/?cb=${Date.now()}#view=site&site=${instance.websiteId}&range=30d`,
    );
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();
    said = await bar(browser);
    // **One thing says "you are here"** ⇒ ⇒ (the wall said it and the
    // website said it ⇒ ⇒ — so the reader could not tell which page he was
    // on ⇒ ⇒) ⇒ ⇒.
    assertEquals(said.activePage, "", "the website's page does not say the wall");
    assertEquals(said.activeSite, "Example Blog", "the website says itself");

    // --- the health page ---
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=status`);
    await browser.waitForSettled();
    said = await bar(browser);
    assertEquals(said.activePage, "Health management", "the health page says itself");
    assertEquals(said.activeSite, "", "no website is open on the health page");

    // --- the instance's settings ---
    // **They are an entry of their own** ⇒ ⇒ (they are what every website
    // inherits ⇒ ⇒ — so they are not one page's own settings ⇒ ⇒) ⇒ ⇒.
    said = await bar(browser);
    assertEquals(said.pages.join(","), "Site overview,Uptime,Telemetry,Organizations,Health management,Global settings",
      "the list has the pages, the telemetry, the organizations and the instance's settings");

    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=settings`);
    await browser.waitForSettled();
    said = await bar(browser);
    assertEquals(said.activePage, "Global settings", "the settings say themselves");
    assertEquals(said.activeSite, "", "no website is open on the settings");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("a website's settings stand by its name, and the others do not", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(`${instance.url}/?cb=${Date.now()}`);
    await browser.waitForSettled();

    // **The overview carries none of its own** ⇒ ⇒ (the instance's settings
    // are in the list ⇒ ⇒).
    const onWall = await browser.eval<number>(
      `document.querySelectorAll('#sumimi-topbar-actions button').length`,
    );
    assertEquals(onWall, 0, "the overview has no settings of its own");

    // **A website's settings stand by the website's name** ⇒ ⇒.
    await browser.goto(
      `${instance.url}/?cb=${Date.now()}#view=site&site=${instance.websiteId}&range=30d`,
    );
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();
    const onSite = await browser.eval<number>(
      `document.querySelectorAll('#sumimi-topbar-actions button').length`,
    );
    assertEquals(onSite, 1, "the website carries its own settings");

    // **And the health page carries none** ⇒ ⇒ (it has none of its own ⇒ ⇒).
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=status`);
    await browser.waitForSettled();
    const onHealth = await browser.eval<number>(
      `document.querySelectorAll('#sumimi-topbar-actions button').length`,
    );
    assertEquals(onHealth, 0, "the health page has no settings of its own");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("clicking the bar moves the light with it", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(`${instance.url}/?cb=${Date.now()}`);
    await browser.waitForSettled();

    // **What the bar says after every click** ⇒ ⇒ (the page that is lit and
    // the website that is lit ⇒ ⇒).
    const said = async () => await browser.eval<{ page: string; site: string }>(`(() => {
      const link = document.querySelector('.side-link.is-active');
      const site = document.querySelector('.side-site.is-active');
      return {
        page: link ? (link.textContent || '').trim() : '',
        site: site ? ((site.querySelector('.side-site-name') || {}).textContent || '') : ''
      };
    })()`);

    // **The overview is lit** ⇒ ⇒ (and nothing else ⇒ ⇒).
    let now = await said();
    assertEquals(now.page, "Site overview", "the overview is lit");
    assertEquals(now.site, "", "no website is lit");

    // **Clicking a website lights that website** ⇒ ⇒ (the bar is not rebuilt
    // when the page changes ⇒ ⇒ — so the light has to be moved by hand ⇒
    // ⇒ ⇒) ⇒ ⇒.
    const first = await browser.eval<string>(`(() => {
      const node = document.querySelector('.side-site');
      return node ? ((node.querySelector('.side-site-name') || {}).textContent || '') : '';
    })()`);
    await browser.click(".side-site");
    await browser.waitForSettled();
    now = await said();
    assertEquals(now.page, "", "the overview is not lit on a website's page");
    assertEquals(now.site, first, "the website that was clicked is lit");

    // **Clicking the health page lights it** ⇒ ⇒.
    // **By its name, not by its position** ⇒ ⇒ ⇒ ⇒ (the list grows ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ and a position is a number that goes stale) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    await browser.clickText("Health management", ".side-list .side-link");
    await browser.waitForSettled();
    now = await said();
    assertEquals(now.page, "Health management", "the health page is lit");
    assertEquals(now.site, "", "no website is lit on the health page");

    // **Clicking the global settings lights them** ⇒ ⇒.
    await browser.clickText("Global settings", ".side-list .side-link");
    await browser.waitForSettled();
    now = await said();
    assertEquals(now.page, "Global settings", "the settings are lit");
    assertEquals(now.site, "", "no website is lit on the settings");

    // **And back to the overview** ⇒ ⇒.
    await browser.clickText("Site overview", ".side-list .side-link");
    await browser.waitForSettled();
    now = await said();
    assertEquals(now.page, "Site overview", "the overview is lit again");
    assertEquals(now.site, "", "no website is lit");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the pointer and the page look different", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(`${instance.url}/?cb=${Date.now()}`);
    await browser.waitForSettled();

    // **The entry under the pointer and the entry you are on are two
    // different things** ⇒ ⇒ (they were both a grey panel ⇒ ⇒ — so
    // hovering looked like being there ⇒ ⇒) ⇒ ⇒.
    const active = await browser.eval<string>(`(() => {
      const node = document.querySelector('.side-link.is-active');
      return node ? getComputedStyle(node).backgroundColor : '';
    })()`);

    await browser.hover(".side-list .side-link:nth-child(2)");
    await new Promise((resolve) => setTimeout(resolve, 150));

    const hovered = await browser.eval<string>(`(() => {
      const node = document.querySelectorAll('.side-link')[1];
      return node ? getComputedStyle(node).backgroundColor : '';
    })()`);

    assertEquals(active !== hovered, true, `the page you are on is ${active}, the pointer's is ${hovered}`);

    // **And the pointer's entry says so** ⇒ ⇒ (a reader has to be able to
    // tell which entry the pointer is on ⇒ ⇒) ⇒ ⇒.
    assertEquals(hovered !== 'rgba(0, 0, 0, 0)', true, "the entry under the pointer is lit");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
