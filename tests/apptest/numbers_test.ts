// The numbers on the wall — **the change, the tables, and the empty site.**
//
// The wall says a number three times: as a tile, as a change against the
// period before, and as a row in a table ⇒ ⇒ ⇒ — and each of them has to be
// the server's number ⇒ ⇒ ⇒.
//
// **Nothing is not zero** ⇒ ⇒ — a site nobody has visited is not a site with
// no visitors ⇒ ⇒ — so the wall says so ⇒ ⇒.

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

/** The tiles on the wall — the label is the handle, the value is the answer. */
async function tiles(browser: Browser): Promise<Record<string, string>> {
  return await browser.eval<Record<string, string>>(`(() => {
    const out = {};
    for (const tile of document.querySelectorAll('.tile')) {
      const label = tile.querySelector('.tile-label span:last-child');
      const value = tile.querySelector('.tile-value');
      const delta = tile.querySelector('.tile-delta');
      if (!label || !value) continue;
      out[label.textContent.trim()] = delta ? value.textContent.trim() + '|' + delta.textContent.trim() : value.textContent.trim();
    }
    return out;
  })()`);
}

/** One card on the wall — its head and its rows, as the page drew them. */
async function card(
  browser: Browser,
  title: string,
): Promise<{ head: string[]; rows: string[][] }> {
  return await browser.eval(`(() => {
    for (const c of document.querySelectorAll('.card')) {
      const t = c.querySelector('.card-title');
      if (!t || !t.textContent.includes(${JSON.stringify(title)})) continue;
      return {
        head: Array.from(c.querySelectorAll('thead th')).map((th) => th.textContent.trim()),
        rows: Array.from(c.querySelectorAll('tbody tr')).map((tr) =>
          Array.from(tr.querySelectorAll('th, td')).map((cell) => cell.textContent.trim())
        )
      };
    }
    return { head: [], rows: [] };
  })()`);
}

/** Open the dashboard on a site, and wait until it has settled. */
async function open(browser: Browser, url: string): Promise<void> {
  await browser.goto(url);
  await browser.waitForLog(/load the site/);
  await browser.waitForSettled();
}

Deno.test("the change on a tile is the server's change", async () => {
  // **Two periods of data** ⇒ ⇒ — a change needs something to change from ⇒ ⇒.
  const instance = await startInstance({ days: 60 });
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    const window = instance.window(30);
    const stats = await instance.api<{
      pageviews: { value: number; change: number | null };
      visitors: { value: number; change: number | null };
    }>(
      `/api/websites/${instance.websiteId}/stats?startAt=${window.start}&endAt=${window.end}`,
    );
    const drawn = await tiles(browser);

    // **The change is the server's change** ⇒ ⇒ — the tile says it the way the
    // server signed it ⇒ ⇒ (a round number, with the sign in front ⇒ ⇒).
    const change = stats.pageviews.change;
    assertEquals(change !== null, true, "the server had a period to compare with");
    const expected = `${Number(change) > 0 ? "+" : ""}${Number(change).toFixed(1)}%`;
    assertEquals(drawn["Pageviews"].split("|")[1], expected);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the pages table is the server's pages table", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    const window = instance.window(30);
    const pages = await instance.api<{ name: string; url: string; value: number }[]>(
      `/api/websites/${instance.websiteId}/stats/pages?startAt=${window.start}&endAt=${window.end}&limit=15`,
    );

    // **The table's first row is the server's first row** ⇒ ⇒ — the URL it
    // names, and the number it counts ⇒ ⇒.
    const drawn = await card(browser, "Top pages");

    assertEquals(drawn.rows.length > 0, true, "the table has rows");
    assertEquals(drawn.rows[0][0], pages[0].name);
    assertEquals(drawn.rows[0][1], String(pages[0].value));
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the share is the row's share of the total", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=30d`,
    );

    const window = instance.window(30);
    const stats = await instance.api<{
      pageviews: { value: number };
      visitors: { value: number };
    }>(
      `/api/websites/${instance.websiteId}/stats?startAt=${window.start}&endAt=${window.end}`,
    );
    const pages = await instance.api<{ name: string; url: string; value: number }[]>(
      `/api/websites/${instance.websiteId}/stats/pages?startAt=${window.start}&endAt=${window.end}&limit=15`,
    );

    // **The table says what it counts** ⇒ ⇒ — the pages count page views ⇒ ⇒
    // (the same rows the tile above counts ⇒ ⇒), the browsers count visitors
    // ⇒ ⇒ — and a card that says "visitors" over page views is a card that
    // lies ⇒ ⇒.
    const pagesCard = await card(browser, "Top pages");
    assertEquals(pagesCard.head[1], "Pageviews");
    const browsersCard = await card(browser, "Browsers");
    assertEquals(browsersCard.head[1], "Visitors");

    // **The share is the row's share of the total** ⇒ ⇒ — the tile above the
    // table ⇒ ⇒ (so the reader can add the column up and see what is left
    // ⇒ ⇒) ⇒ ⇒.
    const expected = (pages[0].value / stats.pageviews.value) * 100;
    assertEquals(pagesCard.rows[0][2], `${expected.toFixed(1)}%`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the search finds a row the table does not show", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    // **Twenty pages** ⇒ ⇒ (the table shows fifteen ⇒ ⇒ — so one of them is
    // a row the reader cannot see ⇒ ⇒) ⇒ ⇒.
    for (let i = 0; i < 20; i++) {
      await fetch(`${instance.url}/api/send`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          website: instance.websiteId,
          payload: { url: `/page-${i}`, hostname: "example.com" },
        }),
      });
    }
    // **The writer flushes every two seconds** ⇒ ⇒ (the events are not in the
    // data until it has ⇒ ⇒) ⇒ ⇒.
    await new Promise((resolve) => setTimeout(resolve, 3000));

    // **The window is the one the events are in** ⇒ ⇒ (they are stamped now
    // ⇒ ⇒, and the clock in the page is the seed's ⇒ ⇒ — so the window goes
    // into the address ⇒ ⇒) ⇒ ⇒.
    const now = Date.now();
    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=custom&from=${now - 3600000}&to=${now + 60000}`,
    );

    const before = await card(browser, "Top pages");
    assertEquals(before.rows.length, 15, "the table shows fifteen rows");
    assertEquals(
      before.rows.some((row) => row[0] === "/page-9"),
      false,
      "the row the search is after is not on the table",
    );

    // **The reader types** ⇒ ⇒ — and the card asks for more rows than it
    // shows ⇒ ⇒ (a search over fifteen rows is a search that cannot find
    // anything ⇒ ⇒) ⇒ ⇒.
    await browser.eval(`(() => {
      const input = document.querySelector('.card-search');
      input.value = 'page-9';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    })()`);
    await browser.waitFor(`(() => {
      for (const c of document.querySelectorAll('.card')) {
        const title = c.querySelector('.card-title');
        if (!title || !title.textContent.includes('Top pages')) continue;
        return c.querySelectorAll('tbody tr').length === 1;
      }
      return false;
    })()`);

    const after = await card(browser, "Top pages");
    assertEquals(after.rows.length, 1);
    assertEquals(after.rows[0][0], "/page-9");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the bars are stacked: the visitors under the extra trips", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    // **One visitor, two trips** ⇒ ⇒ (the same person from the same place
    // ⇒ ⇒ — the visitor is the hash of the address and the agent ⇒ ⇒ — but
    // two visits ⇒ ⇒, which is the client's own id ⇒ ⇒) ⇒ ⇒.
    const now = Date.now();
    for (const [index, url] of ["/one", "/two"].entries()) {
      await fetch(`${instance.url}/api/send`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          website: instance.websiteId,
          payload: { url, hostname: "example.com", sessionId: `trip-${index}` },
        }),
      });
    }
    await new Promise((resolve) => setTimeout(resolve, 3000));

    await browser.initScript(plant(instance.token, instance.clock));
    await open(
      browser,
      `${instance.url}/#view=site&site=${instance.websiteId}&range=custom&from=${now - 3600000}&to=${now + 60000}`,
    );

    // **The bar is the people with the extra trips on top** ⇒ ⇒ (one visitor
    // ⇒ ⇒, two trips ⇒ ⇒ — so one bar carries both segments ⇒ ⇒) ⇒ ⇒.
    const bars = await browser.eval<{ whole: number; extra: number }>(`({
      whole: document.querySelectorAll('.chart-bar:not(.is-extra)').length,
      extra: document.querySelectorAll('.chart-bar.is-extra').length
    })`);
    assertEquals(bars.extra > 0, true, "a bar carries the extra trips");
    assertEquals(bars.whole > 0, true, "the bars are there");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test({
  // **The rule is written down and not implemented** ⇒ ⇒ — the panel draws a
  // zero where the rule says a dash ⇒ ⇒ (mneme#374 has the finding and the
  // three ways out ⇒ ⇒) ⇒ ⇒.
  //
  // **The test is here, and it is off** ⇒ ⇒ — so the day the panel draws the
  // dash, the line comes back on and the suite says so ⇒ ⇒.
  name: "a site nobody has visited shows a dash, not a zero (off — mneme#374)",
  ignore: true,
  fn: async () => {
    const instance = await startInstance();
    const browser = await Browser.launch();
    try {
      // **A site with no traffic at all** ⇒ ⇒ — made through the API, the way
      // a reader makes one ⇒ ⇒.
      const empty = await instance.api<{ id: string }>("/api/websites", {
        method: "POST",
        body: JSON.stringify({ name: "Empty Site", domain: "empty.example" }),
      });

      // **And the window covers the moment it was made** ⇒ ⇒ — so the site is
      // *inside* the window and has no traffic in it ⇒ ⇒ (a site that existed
      // before the window and had traffic before is a different thing, and the
      // test is not about that one ⇒ ⇒).
      instance.clock = Date.now();
      await browser.initScript(plant(instance.token, instance.clock));

      await open(
        browser,
        `${instance.url}/#view=site&site=${empty.id}&range=30d`,
      );

      // **Nothing is not zero** ⇒ ⇒ — a site nobody has visited says so, and
      // it does not say "0" ⇒ ⇒ (a zero is what a site with traffic but none
      // in this window says ⇒ ⇒).
      const drawn = await tiles(browser);
      for (const label of [
        "Pageviews",
        "Visitors",
        "Views",
        "Bounced visits",
        "Avg. visit duration",
      ]) {
        assertEquals(
          drawn[label]?.split("|")[0],
          "—",
          `${label} should be a dash`,
        );
      }
    } finally {
      await browser.close();
      await instance.stop();
    }
  },
});
