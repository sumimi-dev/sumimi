// The uptime — **is the website answering.**
//
// The traffic says how much came; the uptime says whether the site answered
// at all — and that is a different question, with a different denominator
// (a check that could not say anything is left out of it).

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/**
 * The session, planted before the dashboard reads it.
 *
 * **The clock is left alone** ⇒ ⇒ ⇒ (the checks are recorded by the
 * instance, which keeps the real time ⇒ ⇒ ⇒ — and a frozen clock in the
 * page would ask for a window the checks are not in ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
 */
function plant(token: string): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
  `;
}

/** The uptime card, as the page drew it. */
async function card(browser: Browser) {
  return await browser.eval<{
    found: boolean;
    state: string;
    percent: string;
    facts: string;
    bars: number;
    down: number;
    probes: string[];
  }>(`(() => {
    const card = document.querySelector('.uptime-card');
    if (!card) return { found: false, state: '', percent: '', facts: '', bars: 0, down: 0, probes: [] };
    return {
      found: true,
      state: (card.querySelector('.uptime-state') || {}).textContent || '',
      percent: (card.querySelector('.uptime-percent-value') || {}).textContent || '',
      facts: (card.querySelector('.uptime-facts') || {}).textContent || '',
      bars: card.querySelectorAll('.uptime-bar-cell').length,
      down: card.querySelectorAll('.uptime-bar-cell.is-down').length,
      probes: Array.from(card.querySelectorAll('.uptime-probe-url')).map(n => n.textContent || '')
    };
  })()`);
}

Deno.test("the site's page says whether the site is answering", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));

    // **A probe that answers** ⇒ ⇒ ⇒ (the instance's own heartbeat ⇒ ⇒ ⇒ —
    // so the check succeeds without touching the internet ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    const probe = `${instance.url}/api/heartbeat`;
    await instance.api(`/api/websites/${instance.websiteId}/uptime/endpoints`, {
      method: "POST",
      body: JSON.stringify({ url: probe }),
    });
    await instance.api(`/api/websites/${instance.websiteId}/uptime`, {
      method: "POST",
      body: JSON.stringify({ url: probe }),
    });

    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=site&site=${instance.websiteId}&range=7d`);
    await browser.waitForLog(/load the site/);
    await browser.waitForSettled();

    const drawn = await card(browser);
    assertEquals(drawn.found, true, "the site's page has an uptime card");

    // **The state is the newest check** ⇒ ⇒ ⇒ (the site answered ⇒ ⇒ ⇒ — so
    // the card says so ⇒ ⇒ ⇒).
    assertEquals(drawn.state.includes("up"), true, `the state says the site is up: ${drawn.state}`);

    // **The share is the share** ⇒ ⇒ ⇒ (one check, and it was good ⇒ ⇒ ⇒).
    assertEquals(drawn.percent, "100.00%", "the availability of one good check is a hundred");

    // **The bar has a bar** ⇒ ⇒ ⇒ (the window's buckets ⇒ ⇒ ⇒).
    assertEquals(drawn.bars > 0, true, "the bar is drawn");
    assertEquals(drawn.down, 0, "nothing was down");

    // **A website can have more than one probe** ⇒ ⇒ ⇒ (its own domain and
    // the addresses that matter to it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    assertEquals(drawn.probes.length, 2, `the domain and the probe: ${drawn.probes.join(", ")}`);
    assertEquals(drawn.probes.includes(probe), true, "the probe that was added is watched");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the availability is over the window the reader is looking at", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));

    const probe = `${instance.url}/api/heartbeat`;
    await instance.api(`/api/websites/${instance.websiteId}/uptime`, {
      method: "POST",
      body: JSON.stringify({ url: probe }),
    });

    // **The question has a window** ⇒ ⇒ ⇒ (the availability of "the last
    // seven days" is the availability of the checks inside those seven days
    // ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    const now = Date.now();
    const inside = await instance.api<{ availability: { checks: number } }>(
      `/api/websites/${instance.websiteId}/uptime?startAt=${now - 7 * 86400000}&endAt=${now + 60000}&limit=10000`,
    );
    assertEquals(inside.availability.checks, 1, "the check is inside the window");

    const outside = await instance.api<{ availability: { checks: number } }>(
      `/api/websites/${instance.websiteId}/uptime?startAt=${now - 60000}&endAt=${now - 30000}&limit=10000`,
    );
    assertEquals(outside.availability.checks, 0, "the check is outside that window");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
