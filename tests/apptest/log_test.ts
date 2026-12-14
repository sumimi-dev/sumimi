// The wall's numbers, read from the log.
//
// **The panel says what it draws** ⇒ ⇒ (the debug mode writes it into the
// console ⇒ ⇒ — one line per screen ⇒ ⇒) ⇒ ⇒, and this test holds those
// lines against the API's own answer ⇒ ⇒.
//
// **The relations must hold** ⇒ ⇒ (a visit has at least one page view ⇒ ⇒ —
// the visits are never more than the page views ⇒ ⇒; a visitor came, so
// there are never more visitors than visits ⇒ ⇒; and a bounced visit is a
// visitor who did not come back ⇒ ⇒ — so there are never more bounces than
// visitors ⇒ ⇒) ⇒ ⇒.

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

Deno.test("the wall's screens draw the server's numbers", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await browser.goto(`${instance.url}/`);
    await browser.waitForSettled();

    // **The screens said what they drew** ⇒ ⇒ (the debug mode is on ⇒ ⇒ —
    // the fixture turns it on ⇒ ⇒) ⇒ ⇒.
    const said = await browser.logsMatching(/the screen of/);
    assertEquals(said.length > 0, true, "the screens said what they drew");

    for (const entry of said) {
      // **The line carries the numbers** ⇒ ⇒ (one line per screen ⇒ ⇒ — and
      // the numbers are in the line itself ⇒ ⇒, so a test reads them without
      // asking the browser for anything ⇒ ⇒) ⇒ ⇒.
      const match = entry.text.match(/the screen of (.*) (\{.*\})/);
      assertEquals(match !== null, true, `the line says: ${entry.text}`);
      const domain = match![1];
      const drawn = JSON.parse(match![2]);

      // **The numbers the panel drew are the server's numbers** ⇒ ⇒.
      const websites = await instance.api<{ id: string; domain: string; name: string }[]>(
        "/api/websites",
      );
      const site = websites.find((w) => (w.domain || w.name) === domain);
      assertEquals(site !== undefined, true, `the site of the screen: ${domain}`);
      // **The window is the one the panel asked for** ⇒ ⇒ (the log says it
      // ⇒ ⇒ — so the answer is the answer for the same window ⇒ ⇒) ⇒ ⇒.
      const window = drawn.window ?? { start: 0, end: 0 };
      const stats = await instance.api<Record<string, { value: number }>>(
        `/api/websites/${site!.id}/stats?startAt=${window.start}&endAt=${window.end}`,
      );
      assertEquals(drawn.visitors, stats.visitors.value, `${domain}: the visitors`);
      assertEquals(drawn.pageviews, stats.pageviews.value, `${domain}: the page views`);
      assertEquals(drawn.views, stats.views.value, `${domain}: the visits`);
      assertEquals(drawn.bounces, stats.bounces.value, `${domain}: the bounces`);

      // **The relations hold** ⇒ ⇒.
      const pageviews = stats.pageviews.value;
      const visits = stats.views.value;
      const visitors = stats.visitors.value;
      const bounces = stats.bounces.value;
      assertEquals(visits <= pageviews, true, `${domain}: the visits are more than the page views`);
      assertEquals(visitors <= visits, true, `${domain}: the visitors are more than the visits`);
      assertEquals(
        bounces <= visitors,
        true,
        `${domain}: ${bounces} bounces and ${visitors} visitors — a bounce is a visitor`,
      );
    }
  } finally {
    await browser.close();
    await instance.stop();
  }
});
